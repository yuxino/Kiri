//! Prepare complete native offers before taking the system-wide clipboard lock.

use std::path::Path;

use windows::core::{w, Error, Owned, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{BITMAPV5HEADER, BI_BITFIELDS, LCS_GM_IMAGES};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GHND};
use windows::Win32::System::Ole::{CF_DIBV5, CF_HDROP, DROPEFFECT_COPY};
use windows::Win32::UI::Shell::DROPFILES;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};

use super::super::{retry_clipboard_busy, ClipboardFailure};

struct Format {
    id: u32,
    memory: Owned<HGLOBAL>,
}

impl Format {
    fn prepare(id: u32, size: usize, fill: impl FnOnce(&mut [u8])) -> windows::core::Result<Self> {
        // GHND gives us moveable, zero-initialized storage. Keep ownership
        // until SetClipboardData succeeds, including on a busy clipboard.
        unsafe {
            let memory = Owned::new(GlobalAlloc(GHND, size)?);
            let bytes = GlobalLock(*memory).cast::<u8>();
            if bytes.is_null() {
                return Err(Error::from_thread());
            }
            fill(std::slice::from_raw_parts_mut(bytes, size));
            // GlobalUnlock also returns zero when the final lock is released.
            let _ = GlobalUnlock(*memory);
            Ok(Self { id, memory })
        }
    }

    fn named(name: PCWSTR, bytes: &[u8]) -> windows::core::Result<Self> {
        let id = unsafe { RegisterClipboardFormatW(name) };
        if id == 0 {
            return Err(Error::from_thread());
        }
        Self::prepare(id, bytes.len(), |out| out.copy_from_slice(bytes))
    }

    fn publish(self) -> windows::core::Result<()> {
        unsafe { SetClipboardData(self.id, Some(HANDLE(self.memory.0)))? };
        std::mem::forget(self.memory); // Windows now owns the allocation.
        Ok(())
    }
}

struct Owner(HWND);
impl Drop for Owner {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

struct Open;
impl Drop for Open {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

fn offer(formats: [Format; 2]) -> Result<(), ClipboardFailure> {
    // OpenClipboard(NULL) leaves no owner after EmptyClipboard. Use a
    // message-only window on this thread, even for background captures.
    let owner = Owner(
        unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                PCWSTR::null(),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .map_err(ClipboardFailure::failed)?,
    );

    let _open = retry_clipboard_busy(
        || {
            unsafe { OpenClipboard(Some(owner.0)) }
                .map(|_| Open)
                .map_err(|_| ClipboardFailure::Busy)
        },
        std::thread::sleep,
    )?;
    unsafe { EmptyClipboard() }.map_err(ClipboardFailure::failed)?;
    for format in formats {
        format.publish().map_err(ClipboardFailure::failed)?;
    }
    Ok(())
}

pub fn write_image_to_clipboard(png: &[u8]) -> anyhow::Result<()> {
    // Kiri stores image assets as PNG. Offer the original bytes first and
    // prepare the compatible DIB directly in its final allocation.
    let rgba = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .map_err(ClipboardFailure::failed)?
        .into_rgba8();
    let header = BITMAPV5HEADER {
        bV5Size: size_of::<BITMAPV5HEADER>() as u32,
        bV5Width: rgba.width().try_into().map_err(ClipboardFailure::failed)?,
        bV5Height: rgba.height().try_into().map_err(ClipboardFailure::failed)?,
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5SizeImage: rgba.len().try_into().map_err(ClipboardFailure::failed)?,
        bV5RedMask: 0x00ff0000,
        bV5GreenMask: 0x0000ff00,
        bV5BlueMask: 0x000000ff,
        bV5AlphaMask: 0xff000000,
        bV5CSType: 0x73524742, // LCS_sRGB
        bV5Intent: LCS_GM_IMAGES as u32,
        ..Default::default()
    };
    let size = size_of::<BITMAPV5HEADER>() + rgba.len();
    let dib = Format::prepare(CF_DIBV5.0.into(), size, |out| {
        let (prefix, pixels) = out.split_at_mut(size_of::<BITMAPV5HEADER>());
        unsafe {
            prefix
                .as_mut_ptr()
                .cast::<BITMAPV5HEADER>()
                .write_unaligned(header)
        };
        super::super::write_bottom_up_bgra(&rgba, pixels);
    })
    .map_err(ClipboardFailure::failed)?;
    drop(rgba);
    let encoded = Format::named(w!("PNG"), png).map_err(ClipboardFailure::failed)?;
    Ok(offer([encoded, dib])?)
}

pub fn write_file_to_clipboard(path: &Path) -> anyhow::Result<()> {
    let mut path = super::shell_encoded_path(path).map_err(ClipboardFailure::failed)?;
    path.push(0); // CF_HDROP requires a double NUL after the last path.
    let size = size_of::<DROPFILES>() + std::mem::size_of_val(path.as_slice());
    let files = Format::prepare(CF_HDROP.0.into(), size, |out| {
        let header = DROPFILES {
            pFiles: size_of::<DROPFILES>() as u32,
            fWide: true.into(),
            ..Default::default()
        };
        let (prefix, names) = out.split_at_mut(size_of::<DROPFILES>());
        unsafe {
            prefix
                .as_mut_ptr()
                .cast::<DROPFILES>()
                .write_unaligned(header)
        };
        for (dest, unit) in names.chunks_exact_mut(2).zip(path) {
            dest.copy_from_slice(&unit.to_le_bytes());
        }
    })
    .map_err(ClipboardFailure::failed)?;
    let effect = Format::named(w!("Preferred DropEffect"), &DROPEFFECT_COPY.0.to_le_bytes())
        .map_err(ClipboardFailure::failed)?;
    Ok(offer([effect, files])?)
}
