use std::rc::Rc;

use windows::Win32::System::Com::{STGMEDIUM, STGMEDIUM_0};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::DROPEFFECT_MOVE;
use windows::Win32::UI::Shell::{DROPFILES, SHCreateDataObject};

use super::*;

/// What a drag of the file at `path` holds.
fn dragged(path: &str) -> IDataObject {
    let names: Vec<u16> = path.encode_utf16().chain([0, 0]).collect();
    let head = std::mem::size_of::<DROPFILES>();
    // SAFETY: the block is as long as the header and the names written into it, and the data
    // object takes it over.
    unsafe {
        let block = GlobalAlloc(GMEM_MOVEABLE, head + names.len() * 2).unwrap();
        let at = GlobalLock(block).cast::<u8>();
        at.cast::<DROPFILES>().write_unaligned(DROPFILES {
            pFiles: head as u32,
            fWide: true.into(),
            ..Default::default()
        });
        std::ptr::copy_nonoverlapping(names.as_ptr().cast::<u8>(), at.add(head), names.len() * 2);
        let _ = GlobalUnlock(block);
        let data: IDataObject = SHCreateDataObject(None, None, None::<&IDataObject>).unwrap();
        let format = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let medium = STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: block },
            pUnkForRelease: Default::default(),
        };
        data.SetData(&format, &medium, true).unwrap();
        data
    }
}

#[test]
fn the_effect_follows_what_a_drop_would_do() {
    // SAFETY: each test runs on its own thread.
    unsafe { OleInitialize(None).unwrap() };
    let delivered = Rc::new(RefCell::new(Vec::new()));
    let into = Rc::clone(&delivered);
    let target: IDropTarget = Target::new(
        HWND::default(),
        // Taken left of the point 100 only.
        Box::new(|_, (x, _)| x < 100),
        Box::new(move |paths, _| into.borrow_mut().push(paths)),
    )
    .into();
    let data = dragged(r"C:\music\song.m4a");
    let keys = MODIFIERKEYS_FLAGS::default();
    let allowed = DROPEFFECT(DROPEFFECT_COPY.0 | DROPEFFECT_MOVE.0);
    let (left, right) = (POINTL { x: 10, y: 10 }, POINTL { x: 200, y: 10 });
    // SAFETY: calls on our own object, with effects that live through each.
    unsafe {
        let mut effect = allowed;
        target.DragEnter(&data, keys, left, &mut effect).unwrap();
        assert_eq!(effect, DROPEFFECT_COPY);
        let mut effect = allowed;
        target.DragOver(keys, right, &mut effect).unwrap();
        assert_eq!(effect, DROPEFFECT_NONE);
        let mut effect = allowed;
        target.Drop(&data, keys, right, &mut effect).unwrap();
        assert!(delivered.borrow().is_empty());
        let mut effect = allowed;
        target.Drop(&data, keys, left, &mut effect).unwrap();
        assert_eq!(effect, DROPEFFECT_COPY);
    }
    let song = PathBuf::from(r"C:\music\song.m4a");
    assert_eq!(*delivered.borrow(), [vec![song]]);
}
