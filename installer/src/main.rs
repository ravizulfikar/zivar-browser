#![windows_subsystem = "windows"]

mod identity;
mod paint;
mod setup;
mod text;

use std::cell::RefCell;
use std::io::Write;
use std::process::{Command, exit};
use std::ptr::{null, null_mut};
use std::thread;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    EndPaint, InvalidateRect, PAINTSTRUCT, SRCCOPY, ScreenToClient, SelectObject,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VK_ESCAPE, VK_RETURN, VK_SHIFT, VK_SPACE, VK_TAB,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use paint::*;
use setup::to_wide;
use text::Text;

const WIDTH: f32 = 680.0;
const HEIGHT: f32 = 400.0;
const PANEL_WIDTH: f32 = 264.0;
const LEFT: f32 = PANEL_WIDTH + 40.0;
const COLUMN: f32 = WIDTH - LEFT - 40.0;
const BUTTON_TOP: f32 = 322.0;

/// Sent by the worker: how far it is, and a boxed `Outcome` when it ends.
const WM_PROGRESS: u32 = WM_APP + 1;
const WM_FINISHED: u32 = WM_APP + 2;
const ANIMATION_TIMER: usize = 1;

const NORMAL: i32 = 400;
const SEMIBOLD: i32 = 600;

type Outcome = Result<bool, String>;

#[derive(Clone, Copy, PartialEq)]
enum Task {
    Install,
    Update,
    Remove,
}

enum Stage {
    Ready,
    Working,
    /// Holds whether the shortcuts were created.
    Done(bool),
    Failed(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Control {
    Close,
    Website,
    Desktop,
    Primary,
    Secondary,
}

struct App {
    text: &'static Text,
    task: Task,
    stage: Stage,
    desktop: bool,
    /// Where the worker is, and how much of that the mark already shows. Both 0 to 1.
    reached: f32,
    shown: f32,
    outcome: Option<Outcome>,
    hover: Option<Control>,
    pressed: Option<Control>,
    focus: Control,
    /// The focus ring appears once the person uses Tab.
    keyboard: bool,
    controls: Vec<(Control, Rect)>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn with_app<T>(f: impl FnOnce(&mut App) -> T) -> T {
    APP.with_borrow_mut(|app| f(app.as_mut().expect("the app is set before the window")))
}

impl App {
    fn new(task: Task) -> Self {
        Self {
            text: text::current(),
            task,
            stage: Stage::Ready,
            desktop: task == Task::Install || setup::desktop_shortcut_exists(),
            reached: 0.0,
            shown: 0.0,
            outcome: None,
            hover: None,
            pressed: None,
            focus: Control::Primary,
            keyboard: false,
            controls: Vec::new(),
        }
    }

    fn at(&self, x: f32, y: f32) -> Option<Control> {
        self.controls.iter().find(|(_, r)| r.contains(x, y)).map(|(c, _)| *c)
    }

    /// The labels of the main and the second button.
    fn buttons(&self) -> (Option<&'static str>, Option<&'static str>) {
        let t = self.text;
        match (&self.stage, self.task) {
            (Stage::Ready, Task::Install) => (Some(t.install), None),
            (Stage::Ready, Task::Update) => (Some(t.update), None),
            (Stage::Ready, Task::Remove) => (Some(t.remove), Some(t.cancel)),
            (Stage::Working, _) => (None, None),
            (Stage::Done(_), Task::Remove) => (Some(t.close), None),
            (Stage::Done(_), _) => (Some(t.open), Some(t.close)),
            (Stage::Failed(_), _) => (Some(t.retry), Some(t.close)),
        }
    }

    fn title(&self) -> &'static str {
        let t = self.text;
        match (&self.stage, self.task) {
            (Stage::Ready, Task::Install) => t.install_title,
            (Stage::Ready, Task::Update) => t.update_title,
            (Stage::Ready, Task::Remove) => t.remove_title,
            (Stage::Working, Task::Install) => t.installing,
            (Stage::Working, Task::Update) => t.updating,
            (Stage::Working, Task::Remove) => t.removing,
            (Stage::Done(_), Task::Remove) => t.removed_title,
            (Stage::Done(_), _) => t.ready_title,
            (Stage::Failed(_), Task::Remove) => t.remove_failed_title,
            (Stage::Failed(_), _) => t.failed_title,
        }
    }

    fn body(&self) -> &str {
        let t = self.text;
        match (&self.stage, self.task) {
            (Stage::Ready, Task::Install) => t.install_body,
            (Stage::Ready, Task::Update) => t.update_body,
            (Stage::Ready, Task::Remove) => t.remove_body,
            (Stage::Working, _) => t.working_body,
            (Stage::Done(_), Task::Remove) => t.removed_body,
            (Stage::Done(true), _) => t.ready_body,
            (Stage::Done(false), _) => t.no_shortcut,
            (Stage::Failed(message), _) => message,
        }
    }

    /// How much of the mark is lit: it fills while installing and empties while removing.
    fn lit(&self) -> f32 {
        match (&self.stage, self.task) {
            (Stage::Ready, _) => 1.0,
            (Stage::Done(_), Task::Remove) => 0.0,
            (Stage::Done(_), _) => 1.0,
            (_, Task::Remove) => 1.0 - self.shown,
            _ => self.shown,
        }
    }

    fn draw(&mut self, p: &Painter) {
        self.controls.clear();
        p.fill(rect(0.0, 0.0, WIDTH, HEIGHT), 0.0, SURFACE);
        p.fill(rect(0.0, 0.0, PANEL_WIDTH, HEIGHT), 0.0, PANEL);
        p.mark(rect((PANEL_WIDTH - 160.0) / 2.0, 112.0, 160.0, 160.0), self.lit());

        self.draw_website(p);
        if !matches!(self.stage, Stage::Working) {
            self.draw_close(p);
        }

        p.text(self.title(), rect(LEFT, 72.0, COLUMN, 40.0), 26.0, SEMIBOLD, TEXT, Align::Line);
        let body_height = p.text(self.body(), rect(LEFT, 120.0, COLUMN, 180.0), 14.0, NORMAL, MUTED, Align::Wrap);

        match self.stage {
            Stage::Ready => self.draw_details(p, 120.0 + body_height + 24.0),
            Stage::Working => {
                let percent = format!("{}%", (self.shown * 100.0).round());
                p.text(&percent, rect(LEFT, BUTTON_TOP, COLUMN, 38.0), 26.0, SEMIBOLD, ACCENT, Align::Line);
            }
            _ => {}
        }
        self.draw_buttons(p);
    }

    fn draw_website(&mut self, p: &Painter) {
        const LABEL: &str = "zivar.my.id";
        let width = p.text_width(LABEL, 14.0, SEMIBOLD) + 24.0;
        let area = rect((PANEL_WIDTH - width) / 2.0, 324.0, width, 32.0);
        let hover = self.hover == Some(Control::Website);
        if hover {
            p.fill(area, 6.0, RAISED);
        }
        let color = if hover { ACCENT_HOVER } else { ACCENT };
        p.text(LABEL, area, 14.0, SEMIBOLD, color, Align::Center);
        self.place(p, Control::Website, area, 6.0);
    }

    fn draw_close(&mut self, p: &Painter) {
        let area = rect(WIDTH - 46.0, 0.0, 46.0, 32.0);
        let hover = self.hover == Some(Control::Close);
        if hover {
            p.fill(area, 0.0, 0xc42b1c);
        }
        let (x, y) = (area.x + 23.0, 16.0);
        let color = if hover { 0xffffff } else { MUTED };
        p.lines(&[(x - 4.5, y - 4.5), (x + 4.5, y + 4.5)], 1.2, color);
        p.lines(&[(x + 4.5, y - 4.5), (x - 4.5, y + 4.5)], 1.2, color);
        self.place(p, Control::Close, area, 0.0);
    }

    /// The shortcut choice, the version and the folder.
    fn draw_details(&mut self, p: &Painter, top: f32) {
        let mut y = top;
        if self.task != Task::Remove {
            let area = rect(LEFT, y, 28.0 + p.text_width(self.text.desktop, 14.0, NORMAL), 24.0);
            let tick = rect(area.x, y + 3.0, 18.0, 18.0);
            if self.desktop {
                p.fill(tick, 4.0, ACCENT);
                p.lines(&[(area.x + 4.5, y + 12.5), (area.x + 7.8, y + 15.8), (area.x + 13.5, y + 8.7)], 2.0, ON_ACCENT);
            } else {
                let hover = self.hover == Some(Control::Desktop);
                p.stroke(tick, 4.0, 1.5, if hover { TEXT } else { MUTED });
            }
            p.text(self.text.desktop, rect(area.x + 28.0, y, COLUMN - 28.0, 24.0), 14.0, NORMAL, TEXT, Align::Line);
            self.place(p, Control::Desktop, area, 4.0);
            y += 40.0;
        }
        let version = format!("{} {}", self.text.version, setup::VERSION);
        p.text(&version, rect(LEFT, y, COLUMN, 18.0), 12.0, NORMAL, MUTED, Align::Line);
        let folder = setup::install_dir().display().to_string();
        p.text(&folder, rect(LEFT, y + 18.0, COLUMN, 18.0), 12.0, NORMAL, MUTED, Align::Path);
    }

    fn draw_buttons(&mut self, p: &Painter) {
        let mut x = LEFT;
        let (primary, secondary) = self.buttons();
        for (control, label) in [(Control::Primary, primary), (Control::Secondary, secondary)] {
            let Some(label) = label else { continue };
            let width = (p.text_width(label, 14.0, SEMIBOLD) + 44.0).max(104.0);
            let area = rect(x, BUTTON_TOP, width, 38.0);
            let hover = self.hover == Some(control);
            let (fill, color) = match (control, hover) {
                (Control::Primary, false) => (ACCENT, ON_ACCENT),
                (Control::Primary, true) => (ACCENT_HOVER, ON_ACCENT),
                (_, false) => (RAISED, TEXT),
                (_, true) => (RAISED_HOVER, TEXT),
            };
            p.fill(area, 8.0, fill);
            p.text(label, area, 14.0, SEMIBOLD, color, Align::Center);
            self.place(p, control, area, 8.0);
            x += width + 12.0;
        }
    }

    /// Makes an area clickable, and marks it when the keyboard is on it.
    fn place(&mut self, p: &Painter, control: Control, area: Rect, radius: f32) {
        self.controls.push((control, area));
        if self.keyboard && self.focus == control {
            if control == Control::Close {
                p.stroke(area, radius, 2.0, TEXT);
            } else {
                p.focus_ring(area, radius);
            }
        }
    }

    /// Moves the keyboard focus in reading order, with the window's close button last.
    fn move_focus(&mut self, back: bool) {
        use Control::*;
        let order: Vec<_> = [Desktop, Primary, Secondary, Website, Close]
            .into_iter()
            .filter(|c| self.controls.iter().any(|(placed, _)| placed == c))
            .collect();
        if order.is_empty() {
            return;
        }
        if self.keyboard {
            let step = if back { order.len() - 1 } else { 1 };
            let now = order.iter().position(|c| *c == self.focus).unwrap_or(0);
            self.focus = order[(now + step) % order.len()];
        }
        self.keyboard = true;
    }

    fn settle(&mut self) {
        if let Some(outcome) = self.outcome.take() {
            self.stage = match outcome {
                Ok(shortcuts) => Stage::Done(shortcuts),
                Err(message) => Stage::Failed(message),
            };
            self.focus = Control::Primary;
        }
    }
}

fn scale(hwnd: HWND) -> f32 {
    unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0
}

fn redraw(hwnd: HWND) {
    unsafe { InvalidateRect(hwnd, null(), 0) };
}

fn animations_enabled() -> bool {
    let mut enabled: i32 = 1;
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut enabled).cast(), 0) };
    enabled != 0
}

fn activate(hwnd: HWND, control: Control) {
    let (ready, done, task) =
        with_app(|app| (matches!(app.stage, Stage::Ready), matches!(app.stage, Stage::Done(_)), app.task));
    match control {
        Control::Close | Control::Secondary => close(hwnd),
        Control::Website => unsafe {
            ShellExecuteW(hwnd, null(), to_wide(setup::WEBSITE).as_ptr(), null(), null(), SW_SHOWNORMAL);
        },
        Control::Desktop => {
            if ready {
                with_app(|app| app.desktop = !app.desktop);
            }
            redraw(hwnd);
        }
        Control::Primary if done => {
            if task != Task::Remove {
                let _ = Command::new(setup::browser_path()).current_dir(setup::install_dir()).spawn();
            }
            close(hwnd);
        }
        Control::Primary => start(hwnd),
    }
}

fn start(hwnd: HWND) {
    let (task, desktop, text) = with_app(|app| {
        app.stage = Stage::Working;
        app.reached = 0.0;
        app.shown = 0.0;
        app.hover = None;
        (app.task, app.desktop, app.text)
    });
    unsafe { SetTimer(hwnd, ANIMATION_TIMER, 16, None) };
    redraw(hwnd);

    let window = hwnd as isize;
    thread::spawn(move || {
        let progress = |percent: u32| unsafe {
            PostMessageW(window as HWND, WM_PROGRESS, percent as WPARAM, 0);
        };
        let outcome: Outcome = match task {
            Task::Remove => setup::uninstall(text, &progress).map(|()| true),
            _ => setup::install(desktop, text, &progress),
        };
        let outcome = Box::into_raw(Box::new(outcome));
        unsafe { PostMessageW(window as HWND, WM_FINISHED, 0, outcome as LPARAM) };
    });
}

/// Lets the mark catch up with the work, and shows the result once it has.
fn animate(hwnd: HWND) {
    let finished = with_app(|app| {
        let failed = matches!(app.outcome, Some(Err(_)));
        let gap = app.reached - app.shown;
        app.shown = if animations_enabled() { app.shown + (gap * 0.12).max(0.004).min(gap) } else { app.reached };
        let finished = app.outcome.is_some() && (failed || app.shown >= 1.0);
        if finished {
            app.settle();
        }
        finished
    });
    if finished {
        unsafe { KillTimer(hwnd, ANIMATION_TIMER) };
        // Lets the control under a resting mouse react again.
        unsafe {
            let mut point = POINT::default();
            GetCursorPos(&mut point);
            SetCursorPos(point.x, point.y);
        }
    }
    redraw(hwnd);
}

fn close(hwnd: HWND) {
    if !with_app(|app| matches!(app.stage, Stage::Working)) {
        unsafe { DestroyWindow(hwnd) };
    }
}

fn paint_window(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut area = RECT::default();
        GetClientRect(hwnd, &mut area);
        let buffer = CreateCompatibleDC(hdc);
        let bitmap = CreateCompatibleBitmap(hdc, area.right, area.bottom);
        let old = SelectObject(buffer, bitmap);
        with_app(|app| app.draw(&Painter::new(buffer, scale(hwnd))));
        BitBlt(hdc, 0, 0, area.right, area.bottom, buffer, 0, 0, SRCCOPY);
        SelectObject(buffer, old);
        DeleteObject(bitmap);
        DeleteDC(buffer);
        EndPaint(hwnd, &ps);
    }
}

fn point(lparam: LPARAM) -> POINT {
    POINT { x: lparam as i16 as i32, y: (lparam >> 16) as i16 as i32 }
}

fn control_at(hwnd: HWND, p: POINT) -> Option<Control> {
    let scale = scale(hwnd);
    with_app(|app| app.at(p.x as f32 / scale, p.y as f32 / scale))
}

fn set_hover(hwnd: HWND, control: Option<Control>) {
    if with_app(|app| std::mem::replace(&mut app.hover, control) != control) {
        redraw(hwnd);
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return 1,
        WM_PAINT => paint_window(hwnd),
        // Everything that is not a control moves the window.
        WM_NCHITTEST => {
            let mut p = point(lparam);
            unsafe { ScreenToClient(hwnd, &mut p) };
            return if control_at(hwnd, p).is_some() { HTCLIENT } else { HTCAPTION } as LRESULT;
        }
        WM_MOUSEMOVE => {
            set_hover(hwnd, control_at(hwnd, point(lparam)));
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            unsafe { TrackMouseEvent(&mut track) };
        }
        WM_MOUSELEAVE => set_hover(hwnd, None),
        WM_SETCURSOR if (lparam & 0xffff) as u32 == HTCLIENT => {
            unsafe { SetCursor(LoadCursorW(null_mut(), IDC_HAND)) };
            return 1;
        }
        WM_LBUTTONDOWN => {
            let control = control_at(hwnd, point(lparam));
            with_app(|app| {
                app.pressed = control;
                app.keyboard = false;
            });
            unsafe { SetCapture(hwnd) };
            redraw(hwnd);
        }
        WM_LBUTTONUP => {
            unsafe { ReleaseCapture() };
            let pressed = with_app(|app| app.pressed.take());
            if let Some(control) = pressed
                && control_at(hwnd, point(lparam)) == pressed
            {
                activate(hwnd, control);
            }
        }
        WM_KEYDOWN => match wparam as u16 {
            VK_ESCAPE => close(hwnd),
            VK_TAB => {
                let back = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
                with_app(|app| app.move_focus(back));
                redraw(hwnd);
            }
            VK_RETURN | VK_SPACE => {
                let control = with_app(|app| {
                    let control = if app.keyboard { app.focus } else { Control::Primary };
                    app.controls.iter().any(|(c, _)| *c == control).then_some(control)
                });
                // Holding the key down must not press the next screen's button too.
                if let Some(control) = control
                    && lparam & (1 << 30) == 0
                {
                    activate(hwnd, control);
                }
            }
            _ => {}
        },
        WM_PROGRESS => with_app(|app| app.reached = wparam as f32 / 100.0),
        WM_FINISHED => {
            let outcome = unsafe { Box::from_raw(lparam as *mut Outcome) };
            with_app(|app| app.outcome = Some(*outcome));
        }
        WM_TIMER => animate(hwnd),
        WM_DPICHANGED => unsafe {
            let area = &*(lparam as *const RECT);
            SetWindowPos(
                hwnd, null_mut(), area.left, area.top,
                area.right - area.left, area.bottom - area.top, SWP_NOZORDER | SWP_NOACTIVATE,
            );
            redraw(hwnd);
        },
        WM_CLOSE => close(hwnd),
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    0
}

fn open_window() {
    unsafe {
        let instance = GetModuleHandleW(null());
        let class = to_wide("ZivarBrowserSetup");
        let title = to_wide("Zivar Browser Setup");
        let icon = LoadImageW(instance, 1 as *const u16, IMAGE_ICON, 0, 0, LR_DEFAULTSIZE | LR_SHARED);
        RegisterClassW(&WNDCLASSW {
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: icon,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class.as_ptr(),
        });
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW, class.as_ptr(), title.as_ptr(),
            WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX,
            0, 0, WIDTH as i32, HEIGHT as i32,
            null_mut(), null_mut(), instance, null(),
        );
        if hwnd.is_null() {
            return;
        }

        let scale = scale(hwnd);
        let (width, height) = ((WIDTH * scale).round() as i32, (HEIGHT * scale).round() as i32);
        let mut screen = RECT::default();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut screen).cast(), 0);
        SetWindowPos(
            hwnd, null_mut(),
            (screen.left + screen.right - width) / 2, (screen.top + screen.bottom - height) / 2,
            width, height, SWP_NOZORDER,
        );

        // Windows 11 only; older versions ignore both.
        for (attribute, value) in [
            (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND as u32),
            (DWMWA_BORDER_COLOR, 0x0042_3124),
        ] {
            DwmSetWindowAttribute(hwnd, attribute as u32, (&raw const value).cast(), 4);
        }
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetForegroundWindow(hwnd);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&msg);
        }
    }
}

/// What Zivar itself starts when the person updates it from the About page. The first call runs
/// while Zivar is open and reports percentages; the second waits until it has closed.
fn update_from_browser() -> bool {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("/update") => {
            let say = |line: String| {
                let mut out = std::io::stdout();
                let _ = writeln!(out, "{line}").and_then(|()| out.flush());
            };
            if let Err(message) = setup::update_running(text::current(), &|n| say(n.to_string())) {
                say(format!("error: {}", message.replace('\n', " ")));
                exit(1);
            }
            true
        }
        Some("/finish-update") => {
            let pid = args.get(1).and_then(|pid| pid.parse().ok()).unwrap_or(0);
            setup::finish_update(pid, args.iter().any(|arg| arg == "/reopen"));
            true
        }
        _ => false,
    }
}

fn main() {
    if update_from_browser() {
        return;
    }
    let task = if setup::runs_as_uninstaller() {
        Task::Remove
    } else if setup::browser_path().exists() {
        Task::Update
    } else {
        Task::Install
    };

    let quiet = std::env::args().any(|arg| arg.eq_ignore_ascii_case("/quiet"));
    let removed = if quiet {
        let text = text::current();
        let result = match task {
            Task::Remove => setup::uninstall(text, &|_| {}),
            Task::Install | Task::Update => {
                let desktop = task == Task::Install || setup::desktop_shortcut_exists();
                setup::install(desktop, text, &|_| {}).map(|_| ())
            }
        };
        if result.is_err() {
            exit(1);
        }
        task == Task::Remove
    } else {
        start_gdiplus();
        APP.set(Some(App::new(task)));
        open_window();
        with_app(|app| app.task == Task::Remove && matches!(app.stage, Stage::Done(_)))
    };
    if removed {
        setup::remove_self();
    }
}
