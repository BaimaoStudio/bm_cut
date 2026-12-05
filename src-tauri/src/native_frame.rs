//! Match the opaque drawer's lower corners at the current display scale.
#[link(name = "user32")]
extern "system" {
    fn SetWindowRgn(hwnd: isize, region: isize, redraw: i32) -> i32;
}
#[link(name = "gdi32")]
extern "system" {
    fn CreateRoundRectRgn(left: i32, top: i32, right: i32, bottom: i32, w: i32, h: i32) -> isize;
    fn DeleteObject(object: isize) -> i32;
}

pub fn clip(hwnd: isize, width: i32, height: i32, scale: f64) {
    let radius = (12.0 * scale).round() as i32;
    // The upper arc sits above the screen so the top edge stays flush.
    // Windows owns the region after a successful SetWindowRgn call.
    unsafe {
        let region = CreateRoundRectRgn(0, -radius, width + 1, height + 1, radius * 2, radius * 2);
        if region != 0 && SetWindowRgn(hwnd, region, 1) == 0 {
            DeleteObject(region);
        }
    }
}
