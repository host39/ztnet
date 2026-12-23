use windows::Win32::Foundation::{PROPERTYKEY, SIZE};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, HBITMAP,
    ReleaseDC,
};
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_AppUserModel_ID, PKEY_Link_Arguments, PKEY_Link_TargetParsingPath,
};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, IEnumShellItems, IShellItem, IShellItem2, IShellItemImageFactory,
    SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY, SIIGBF_ICONONLY,
};
use windows::core::{Interface, PWSTR, Result, w};

/// Icons are shown at half this size, or as large on a dense screen.
const ICON: i32 = 48;

/// An entry of the Start menu.
#[derive(Clone, Debug)]
pub struct StartApp {
    pub name: String,
    /// The program a shortcut starts, and what it passes. Empty for a Store app.
    pub target: String,
    pub arguments: String,
    /// `<package family>!<application>` for a Store app.
    pub app_user_model_id: String,
    pub icon: Option<Icon>,
}

/// Four bytes for each pixel, row by row: red, green, blue, opacity.
#[derive(Clone, Debug)]
pub struct Icon {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Everything in this user's Start menu, Store apps included.
pub fn start_apps() -> Vec<StartApp> {
    // A thread of its own, so the caller's COM settings do not matter.
    std::thread::spawn(|| {
        // SAFETY: the thread is new; its COM objects are gone before the matching call.
        unsafe {
            if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
                return Vec::new();
            }
            let apps = list().unwrap_or_default();
            CoUninitialize();
            apps
        }
    })
    .join()
    .unwrap_or_default()
}

fn list() -> Result<Vec<StartApp>> {
    // SAFETY: COM is ready on this thread, and the constants are valid.
    let items: IEnumShellItems = unsafe {
        let folder: IShellItem = SHCreateItemFromParsingName(w!("shell:AppsFolder"), None)?;
        folder.BindToHandler(None, &BHID_EnumItems)?
    };
    let mut apps = Vec::new();
    loop {
        let mut item = [None];
        // SAFETY: the array has room for the one item asked for.
        unsafe { items.Next(&mut item, None)? };
        let [Some(item)] = item else { return Ok(apps) };
        // SAFETY: the item is valid; the name is ours to free, which `take` does.
        let Ok(name) = (unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }) else {
            continue;
        };
        apps.push(StartApp {
            name: take(name),
            target: property(&item, &PKEY_Link_TargetParsingPath),
            arguments: property(&item, &PKEY_Link_Arguments),
            app_user_model_id: property(&item, &PKEY_AppUserModel_ID),
            icon: icon(&item).ok(),
        });
    }
}

/// Copies text that Windows allocated and frees it.
fn take(text: PWSTR) -> String {
    // SAFETY: the callers pass text ending with a zero that COM gave them to free.
    unsafe {
        let copy = String::from_utf16_lossy(text.as_wide());
        CoTaskMemFree(Some(text.0.cast_const().cast()));
        copy
    }
}

fn property(item: &IShellItem, key: &PROPERTYKEY) -> String {
    item.cast::<IShellItem2>()
        // SAFETY: the item and the key are valid.
        .and_then(|item| unsafe { item.GetString(key) })
        .map(take)
        .unwrap_or_default()
}

fn icon(item: &IShellItem) -> Result<Icon> {
    let size = SIZE { cx: ICON, cy: ICON };
    // SAFETY: the item is valid; the bitmap is ours to delete.
    unsafe {
        let bitmap = item
            .cast::<IShellItemImageFactory>()?
            .GetImage(size, SIIGBF_ICONONLY)?;
        let pixels = pixels(bitmap);
        let _ = DeleteObject(bitmap.into());
        pixels.ok_or_else(windows::core::Error::from_thread)
    }
}

fn pixels(bitmap: HBITMAP) -> Option<Icon> {
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: ICON,
            // The top row first.
            biHeight: -ICON,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let side = ICON.cast_unsigned();
    let mut pixels = vec![0_u8; (side * side * 4) as usize];
    // SAFETY: the buffer holds the size the header asks for.
    let rows = unsafe {
        let screen = GetDC(None);
        let buffer = pixels.as_mut_ptr().cast();
        let rows = GetDIBits(
            screen,
            bitmap,
            0,
            side,
            Some(buffer),
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, screen);
        rows
    };
    if rows != ICON {
        return None;
    }
    // Windows gives blue first, and colors already multiplied by the opacity.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        let opacity = u32::from(pixel[3]);
        for color in &mut pixel[..3] {
            let plain = (u32::from(*color) * 255).checked_div(opacity);
            *color = plain.unwrap_or(0).min(255) as u8;
        }
    }
    Some(Icon {
        width: side,
        height: side,
        pixels,
    })
}
