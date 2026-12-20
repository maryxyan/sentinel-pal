#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[cfg(windows)]
extern "system" {
    fn GetForegroundWindow() -> isize;
    fn GetWindowRect(window: isize, rect: *mut Rect) -> i32;
    fn GetWindowTextLengthW(window: isize) -> i32;
    fn GetWindowTextW(window: isize, text: *mut u16, max_count: i32) -> i32;
    fn IsIconic(window: isize) -> i32;
}

#[cfg(windows)]
pub fn foreground_window_rect(excluded_title: &str) -> Option<(isize, Rect)> {
    unsafe {
        let window = GetForegroundWindow();
        if window == 0 || IsIconic(window) != 0 {
            return None;
        }

        let length = GetWindowTextLengthW(window);
        if length > 0 {
            let mut title = vec![0u16; (length + 1) as usize];
            GetWindowTextW(window, title.as_mut_ptr(), length + 1);
            let title = String::from_utf16_lossy(&title).to_lowercase();
            if title.contains(&excluded_title.to_lowercase()) {
                return None;
            }
        }

        let mut rect = Rect::default();
        if GetWindowRect(window, &mut rect) == 0 {
            return None;
        }
        Some((window, rect))
    }
}

#[cfg(not(windows))]
pub fn foreground_window_rect(_excluded_title: &str) -> Option<(isize, Rect)> {
    None
}
