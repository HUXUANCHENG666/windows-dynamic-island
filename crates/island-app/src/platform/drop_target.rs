use island_core::shelf::ShelfItem;
use std::path::Path;
use std::sync::mpsc::Sender;
use windows::core::{implement, Result};
use windows::Win32::Foundation::{HWND, LPARAM, POINTL, WPARAM};
use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, RegisterDragDrop, RevokeDragDrop, CF_HDROP, DROPEFFECT,
    DROPEFFECT_COPY, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_APP_DROP_EVENT: u32 = 0x8000 + 44;

#[derive(Debug, Clone)]
pub enum DropEvent {
    Hover(bool),
    Dropped(Vec<ShelfItem>),
}

#[implement(IDropTarget)]
struct IslandDropTarget {
    hwnd: HWND,
    tx: Sender<DropEvent>,
}

impl IslandDropTarget {
    fn has_file_drop(data: Option<&IDataObject>) -> bool {
        let Some(obj) = data else { return false };
        let fmt = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        unsafe { obj.QueryGetData(&fmt).is_ok() }
    }

    fn extract_files(data: Option<&IDataObject>) -> Vec<ShelfItem> {
        let Some(obj) = data else { return Vec::new() };
        let fmt = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let Ok(mut medium) = (unsafe { obj.GetData(&fmt) }) else {
            return Vec::new();
        };
        let mut items = Vec::new();
        unsafe {
            let hdrop = HDROP(medium.u.hGlobal.0);
            let count = DragQueryFileW(hdrop, u32::MAX, None);
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None) as usize;
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; len + 1];
                DragQueryFileW(hdrop, i, Some(&mut buf));
                let full_path = String::from_utf16_lossy(&buf[..len]);
                let p = Path::new(&full_path);
                let is_dir = p.is_dir();
                if !is_dir && !p.is_file() {
                    continue;
                }
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| full_path.clone());
                let size_bytes = if is_dir {
                    0
                } else {
                    std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)
                };
                items.push(ShelfItem {
                    full_path,
                    name,
                    size_bytes,
                    is_dir,
                });
            }
            windows::Win32::System::Ole::ReleaseStgMedium(&mut medium);
        }
        items
    }

    fn notify(&self, event: DropEvent) {
        let _ = self.tx.send(event);
        unsafe {
            let _ = PostMessageW(self.hwnd, WM_APP_DROP_EVENT, WPARAM(0), LPARAM(0));
        }
    }
}

impl IDropTarget_Impl for IslandDropTarget_Impl {
    fn DragEnter(
        &self,
        pdataobj: Option<&IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let ok = IslandDropTarget::has_file_drop(pdataobj);
        unsafe {
            *pdweffect = if ok { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
        }
        if ok {
            self.notify(DropEvent::Hover(true));
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        unsafe {
            *pdweffect = DROPEFFECT_COPY;
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.notify(DropEvent::Hover(false));
        Ok(())
    }

    fn Drop(
        &self,
        pdataobj: Option<&IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let items = IslandDropTarget::extract_files(pdataobj);
        unsafe {
            *pdweffect = if items.is_empty() {
                DROPEFFECT_NONE
            } else {
                DROPEFFECT_COPY
            };
        }
        self.notify(DropEvent::Dropped(items));
        Ok(())
    }
}

pub struct DropRegistration {
    hwnd: HWND,
    registered: bool,
}

impl DropRegistration {
    pub fn register(hwnd: HWND, tx: Sender<DropEvent>) -> Self {
        let target: IDropTarget = IslandDropTarget { hwnd, tx }.into();
        let registered = unsafe { RegisterDragDrop(hwnd, &target).is_ok() };
        Self { hwnd, registered }
    }
}

impl Drop for DropRegistration {
    fn drop(&mut self) {
        if self.registered {
            unsafe {
                let _ = RevokeDragDrop(self.hwnd);
            }
        }
    }
}
