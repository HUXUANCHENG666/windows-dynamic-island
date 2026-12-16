use crate::translation::TranslateTurn;
use std::collections::VecDeque;

/// Validates local Whisper ggml model integrity by size + header magic.
pub struct WhisperModelFile;

impl WhisperModelFile {
    pub const FILE_NAME: &'static str = "ggml-small-q5_1.bin";
    pub const LEGACY_FILE_NAME: &'static str = "ggml-base-q5_1.bin";
    pub const MIN_BYTES: u64 = 150_000_000;
    pub const MAX_BYTES: u64 = 230_000_000;

    pub const SOURCES: [&'static str; 3] = [
        "https://hf-mirror.com/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin",
        "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin",
        "https://huggingface.co/sandrohanea/whisper.net/resolve/v5/q5_1/ggml-small.bin",
    ];

    pub fn looks_valid(len: u64, header: &[u8]) -> bool {
        if len < Self::MIN_BYTES || len > Self::MAX_BYTES || header.len() < 4 {
            return false;
        }
        const MAGICS: [&[u8; 4]; 7] = [
            b"ggml", b"lmgg", b"ggmf", b"fmgg", b"ggjt", b"tjgg", b"GGUF",
        ];
        MAGICS.iter().any(|m| &header[..4] == *m)
    }
}

/// Linear streaming resampler converting arbitrary WASAPI mix format to 16 kHz mono f32.
pub struct StreamResampler {
    pub src_rate: u32,
    pub channels: usize,
    pos: f64,
    prev_sample: f32,
    has_prev: bool,
}

impl StreamResampler {
    pub const TARGET_RATE: u32 = 16_000;

    pub fn new(src_rate: u32, channels: usize) -> Self {
        Self {
            src_rate: src_rate.max(8_000),
            channels: channels.max(1),
            pos: 0.0,
            prev_sample: 0.0,
            has_prev: false,
        }
    }

    pub fn push_interleaved_f32(&mut self, interleaved: &[f32], out: &mut Vec<f32>) {
        let ch = self.channels;
        let frames = interleaved.len() / ch;
        if frames == 0 {
            return;
        }
        let mono_at = |idx: usize| -> f32 {
            let base = idx * ch;
            let mut sum = 0.0f32;
            for c in 0..ch {
                sum += interleaved[base + c];
            }
            (sum / ch as f32).clamp(-1.0, 1.0)
        };
        self.resample_frames(frames, mono_at, out);
    }

    pub fn push_interleaved_i16(&mut self, interleaved: &[i16], out: &mut Vec<f32>) {
        let ch = self.channels;
        let frames = interleaved.len() / ch;
        if frames == 0 {
            return;
        }
        let mono_at = |idx: usize| -> f32 {
            let base = idx * ch;
            let mut sum = 0.0f32;
            for c in 0..ch {
                sum += interleaved[base + c] as f32 / 32768.0;
            }
            (sum / ch as f32).clamp(-1.0, 1.0)
        };
        self.resample_frames(frames, mono_at, out);
    }

    fn resample_frames<F: Fn(usize) -> f32>(&mut self, frames: usize, mono_at: F, out: &mut Vec<f32>) {
        if self.src_rate == Self::TARGET_RATE {
            for i in 0..frames {
                let s = mono_at(i);
                out.push(s);
                self.prev_sample = s;
                self.has_prev = true;
            }
            return;
        }

        let step = self.src_rate as f64 / Self::TARGET_RATE as f64;
        while self.pos < frames as f64 {
            let i0 = self.pos.floor() as isize;
            let frac = (self.pos - i0 as f64) as f32;
            let s0 = if i0 < 0 {
                if self.has_prev { self.prev_sample } else { mono_at(0) }
            } else {
                mono_at(i0 as usize)
            };
            let i1 = (i0 + 1).clamp(0, (frames - 1) as isize) as usize;
            let s1 = mono_at(i1);
            out.push(s0 + (s1 - s0) * frac);
            self.pos += step;
        }
        self.pos -= frames as f64;
        self.prev_sample = mono_at(frames - 1);
        self.has_prev = true;
    }
}

#[derive(Debug, Clone)]
pub struct SpeechChunk {
    pub utterance_id: u32,
    pub samples: Vec<f32>,
    pub is_final: bool,
}

/// Energy-based VAD segmenter producing live streaming partials (~0.26s) and final utterances.
pub struct SpeechSegmenter {
    pending: Vec<f32>,
    utterance: Vec<f32>,
    preroll: VecDeque<f32>,
    in_speech: bool,
    hangover: usize,
    speech_frames: usize,
    last_partial_frames: usize,
    utterance_id: u32,
}

impl Default for SpeechSegmenter {
    fn default() -> Self {
        Self::new()
    }
}

impl SpeechSegmenter {
    pub const FRAME_SAMPLES: usize = 320; // 20 ms at 16 kHz
    pub const SPEECH_RMS: f32 = 0.015;
    pub const HANGOVER_FRAMES: usize = 32; // ~640 ms silence tail
    pub const MIN_SPEECH_FRAMES: usize = 12;
    pub const PARTIAL_FRAMES: usize = 16; // ~0.32 s between live caption refreshes
    pub const MAX_SPEECH_FRAMES: usize = 700; // ~14 s cap
    pub const PREROLL_FRAMES: usize = 10;

    pub fn new() -> Self {
        Self {
            pending: Vec::with_capacity(Self::FRAME_SAMPLES * 4),
            utterance: Vec::with_capacity(16_000 * 4),
            preroll: VecDeque::with_capacity(Self::PREROLL_FRAMES * Self::FRAME_SAMPLES),
            in_speech: false,
            hangover: 0,
            speech_frames: 0,
            last_partial_frames: 0,
            utterance_id: 1,
        }
    }

    pub fn push(&mut self, samples: &[f32]) -> Vec<SpeechChunk> {
        self.pending.extend_from_slice(samples);
        let mut out = Vec::new();
        while self.pending.len() >= Self::FRAME_SAMPLES {
            let frame: Vec<f32> = self.pending.drain(..Self::FRAME_SAMPLES).collect();
            if let Some(chunk) = self.accept(&frame) {
                out.push(chunk);
            }
        }
        out
    }

    pub fn flush(&mut self) -> Option<SpeechChunk> {
        let chunk = if self.in_speech && self.speech_frames >= Self::MIN_SPEECH_FRAMES {
            Some(SpeechChunk {
                utterance_id: self.utterance_id,
                samples: self.utterance.clone(),
                is_final: true,
            })
        } else {
            None
        };
        self.reset();
        chunk
    }

    pub fn reset(&mut self) {
        self.pending.clear();
        self.utterance.clear();
        self.preroll.clear();
        self.in_speech = false;
        self.hangover = 0;
        self.speech_frames = 0;
        self.last_partial_frames = 0;
        self.utterance_id = self.utterance_id.wrapping_add(1).max(1);
    }

    fn accept(&mut self, frame: &[f32]) -> Option<SpeechChunk> {
        let voiced = rms(frame) >= Self::SPEECH_RMS;
        if !self.in_speech {
            self.remember_preroll(frame);
            if !voiced {
                return None;
            }
            self.in_speech = true;
            self.hangover = Self::HANGOVER_FRAMES;
            self.speech_frames = 1;
            self.last_partial_frames = 0;
            self.utterance.extend(self.preroll.drain(..));
            return self.maybe_emit(self.utterance_frames() >= Self::MAX_SPEECH_FRAMES);
        }

        self.utterance.extend_from_slice(frame);
        if voiced {
            self.hangover = Self::HANGOVER_FRAMES;
            self.speech_frames += 1;
        } else if self.hangover > 0 {
            self.hangover -= 1;
        }

        let force_final = self.hangover == 0 || self.utterance_frames() >= Self::MAX_SPEECH_FRAMES;
        self.maybe_emit(force_final)
    }

    fn maybe_emit(&mut self, force_final: bool) -> Option<SpeechChunk> {
        if force_final {
            let chunk = if self.speech_frames >= Self::MIN_SPEECH_FRAMES {
                Some(SpeechChunk {
                    utterance_id: self.utterance_id,
                    samples: self.utterance.clone(),
                    is_final: true,
                })
            } else {
                None
            };
            self.utterance.clear();
            self.in_speech = false;
            self.hangover = 0;
            self.speech_frames = 0;
            self.last_partial_frames = 0;
            self.utterance_id = self.utterance_id.wrapping_add(1).max(1);
            return chunk;
        }

        let total = self.utterance_frames();
        if self.speech_frames >= Self::MIN_SPEECH_FRAMES
            && total.saturating_sub(self.last_partial_frames) >= Self::PARTIAL_FRAMES
        {
            self.last_partial_frames = total;
            return Some(SpeechChunk {
                utterance_id: self.utterance_id,
                samples: self.utterance.clone(),
                is_final: false,
            });
        }
        None
    }

    fn utterance_frames(&self) -> usize {
        self.utterance.len() / Self::FRAME_SAMPLES
    }

    fn remember_preroll(&mut self, frame: &[f32]) {
        let cap = Self::PREROLL_FRAMES * Self::FRAME_SAMPLES;
        for &s in frame {
            self.preroll.push_back(s);
            while self.preroll.len() > cap {
                self.preroll.pop_front();
            }
        }
    }
}

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f32 = samples.iter().map(|&x| x * x).sum();
    (sum / samples.len() as f32).sqrt()
}

pub fn collapse_transcript(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_ws = false;
    for ch in raw.trim().chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out
}

pub fn is_usable_transcript(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return false;
    }
    // Filter common Whisper silence hallucinations like "[BLANK_AUDIO]", "(music)", "..."
    if (t.starts_with('[') && t.ends_with(']')) || (t.starts_with('(') && t.ends_with(')')) {
        return false;
    }
    t.chars().any(|c| c.is_alphanumeric())
}

#[derive(Debug, Clone)]
pub struct CaptionEntry {
    pub utterance_id: u32,
    pub source: String,
    pub translation: Option<String>,
    pub is_final: bool,
}

/// Bounded 40-caption scrollable chain with 3-turn context window for LLM translation continuity.
#[derive(Debug, Default, Clone)]
pub struct CaptionChain {
    entries: Vec<CaptionEntry>,
}

impl CaptionChain {
    pub const MAX_ENTRIES: usize = 40;

    pub fn entries(&self) -> &[CaptionEntry] {
        &self.entries
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn upsert_source(&mut self, utterance_id: u32, source: String, is_final: bool) {
        if source.trim().is_empty() && !is_final {
            return;
        }
        if let Some(existing) = self.entries.iter_mut().rev().find(|e| e.utterance_id == utterance_id) {
            if !source.trim().is_empty() {
                existing.source = source;
            }
            existing.is_final = existing.is_final || is_final;
            return;
        }
        if source.trim().is_empty() {
            return;
        }
        self.entries.push(CaptionEntry {
            utterance_id,
            source,
            translation: None,
            is_final,
        });
        if self.entries.len() > Self::MAX_ENTRIES {
            let excess = self.entries.len() - Self::MAX_ENTRIES;
            self.entries.drain(..excess);
        }
    }

    pub fn set_translation(&mut self, utterance_id: u32, translation: String) {
        if let Some(existing) = self.entries.iter_mut().rev().find(|e| e.utterance_id == utterance_id) {
            existing.translation = Some(translation);
        }
    }

    pub fn recent_context(&self, exclude_utterance: u32, max_turns: usize) -> Vec<TranslateTurn> {
        let mut turns: Vec<TranslateTurn> = self
            .entries
            .iter()
            .rev()
            .filter(|e| e.utterance_id != exclude_utterance && e.is_final)
            .filter_map(|e| {
                let tr = e.translation.as_ref()?;
                if e.source.trim().is_empty() || tr.trim().is_empty() {
                    None
                } else {
                    Some(TranslateTurn {
                        source: e.source.clone(),
                        translation: tr.clone(),
                    })
                }
            })
            .take(max_turns)
            .collect();
        turns.reverse();
        turns
    }
}
