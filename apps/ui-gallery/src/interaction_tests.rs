use super::*;
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{LogicalPosition, LogicalSize, Window};
use weiwan_windows_app::Desk;

fn pointer(window: &Window, x: f32, y: f32, pressed: bool) {
    let position = LogicalPosition::new(x, y);
    window.dispatch_event(WindowEvent::PointerMoved { position });
    let button = PointerEventButton::Left;
    window.dispatch_event(if pressed {
        WindowEvent::PointerPressed { position, button }
    } else {
        WindowEvent::PointerReleased { position, button }
    });
}

fn click(window: &Window, x: f32, y: f32) {
    pointer(window, x, y, true);
    pointer(window, x, y, false);
}

fn key(window: &Window, text: impl Into<slint::SharedString>) {
    let text = text.into();
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
}

#[test]
fn slider_gestures_list_focus_and_volume_popup() {
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: false,
            threading: true,
            renderer_name: Some("software".into()),
        },
    )))
    .unwrap();
    let gallery = ComponentGallery::new().unwrap();
    gallery.show().unwrap();
    gallery.window().set_size(LogicalSize::new(1200., 760.));
    gallery.window().take_snapshot().unwrap();
    let (x, y) = (gallery.get_slider_x(), gallery.get_slider_y());
    let original = gallery.get_progress();
    pointer(gallery.window(), x, y - 40., true);
    pointer(gallery.window(), x, y, false);
    assert_eq!(gallery.get_progress(), original);
    pointer(gallery.window(), x, y, true);
    assert_eq!(gallery.get_progress(), original);
    pointer(gallery.window(), x, y, false);
    assert!(gallery.get_progress() > 0.7);
    let theme = gallery.global::<Theme>();
    theme.set_mobile(true);
    assert!(theme.get_button_target() >= 48.);
    let height = theme.get_button_height();
    theme.set_font_scale(1.3);
    assert!(theme.get_button_height() > height);
    assert!(theme.get_button_target() >= theme.get_button_height());

    let ui = DesktopWindow::new().unwrap();
    ui.show().unwrap();
    let window = ui.window();
    window.set_size(LogicalSize::new(1200., 760.));
    LibraryView::install(&ui, fixtures(2));
    let played = Rc::new(Cell::new(0));
    let observed = played.clone();
    ui.on_play_song(move |_| observed.set(observed.get() + 1));
    window.take_snapshot().unwrap();
    click(window, 420., 215.);
    assert!(ui.get_selected_id() >= 0);
    let enter = || {
        window.dispatch_event(WindowEvent::KeyPressed {
            text: slint::platform::Key::Return.into(),
        });
        window.dispatch_event(WindowEvent::KeyReleased {
            text: slint::platform::Key::Return.into(),
        });
    };
    enter();
    assert_eq!(played.get(), 1);
    ui.invoke_open_search();
    enter();
    assert_eq!(played.get(), 1);
    window.dispatch_event(WindowEvent::KeyPressed {
        text: slint::platform::Key::Tab.into(),
    });
    assert!(ui.global::<DesktopTheme>().get_keyboard_focus_visible());

    // Player bar at 1200×760. A mute toggle restores the last non-zero slider setting.
    click(window, 1120., 720.);
    assert!(!ui.global::<DesktopTheme>().get_keyboard_focus_visible());
    let previous = ui.get_volume();
    assert!((0.1..0.8).contains(&previous));
    click(window, 1089., 720.);
    assert_eq!(ui.get_volume(), 0.);
    click(window, 1061., 720.);
    assert_eq!(ui.get_volume(), previous);

    use slint::platform::Key;
    ui.set_current_id(0);
    let toggles = Rc::new(Cell::new(0));
    let count = toggles.clone();
    ui.on_toggle_play(move || count.set(count.get() + 1));
    let seeks = Rc::new(Cell::new(0));
    let count = seeks.clone();
    ui.on_seek(move |_| count.set(count.get() + 1));
    let skips = Rc::new(Cell::new(0));
    let count = skips.clone();
    ui.on_skip(move |_| count.set(count.get() + 1));
    window.take_snapshot().unwrap();
    click(window, 1120., 720.);
    let old = ui.get_volume();
    key(window, Key::RightArrow);
    assert!(ui.get_volume() > old);
    assert_eq!(seeks.get(), 0);
    key(window, Key::Backtab);
    key(window, " ");
    assert_eq!(toggles.get(), 0);
    ui.invoke_open_search();
    ui.set_query("one two".into());
    window.dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    key(window, Key::LeftArrow);
    key(window, Key::RightArrow);
    assert_eq!(skips.get(), 0);
    let latest = Rc::new(std::cell::RefCell::new(String::new()));
    let action = latest.clone();
    ui.global::<Desk>().on_act(move |kind, _| {
        action.replace(kind.to_string());
    });
    key(window, "J");
    assert_eq!(latest.borrow().as_str(), "queue");
    window.dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
    let desk = ui.global::<Desk>();
    desk.set_modal("edit".into());
    desk.set_edit_dirty(false);
    key(window, Key::Return);
    assert_ne!(latest.borrow().as_str(), "confirm");
    desk.set_edit_dirty(true);
    key(window, Key::Return);
    assert_eq!(latest.borrow().as_str(), "confirm");
    desk.set_modal("".into());
    ui.set_query("".into());
    ui.set_current_id(-1);
    ui.set_page(11);
    desk.set_in_playlist(true);
    desk.set_sort(-1);
    desk.set_heading("测试歌单".into());
    desk.set_subtitle("2 首".into());
    let moved = Rc::new(Cell::new(None));
    let observed = moved.clone();
    desk.on_move(move |kind, from, to| {
        assert_eq!(kind, "playlist");
        observed.set(Some((from, to)));
    });
    window.take_snapshot().unwrap();
    click(window, 274., 313.);
    assert_eq!(moved.get(), None);
    let before = played.get();
    click(window, 317., 313.);
    assert_eq!(played.get(), before + 1);
    pointer(window, 274., 313., true);
    pointer(window, 274., 361., false);
    assert_eq!(moved.get(), Some((0, 1)));
    desk.set_in_playlist(false);
    ui.set_page(0);
    window.set_size(LogicalSize::new(860., 560.));
    window.take_snapshot().unwrap();
    click(window, 826., 520.);
    window.take_snapshot().unwrap();
    click(window, 826., 426.);
    let adjusted = ui.get_volume();
    assert!((0.1..0.9).contains(&adjusted) && adjusted != previous);

    let mobile = MobileWindow::new().unwrap();
    mobile.global::<Theme>().set_mobile(true);
    mobile_fixture::show(&mobile, "folder-picker", 8);
    mobile.show().unwrap();
    let window = mobile.window();
    window.set_size(LogicalSize::new(360., 780.));
    window.take_snapshot().unwrap();
    let actions = Rc::new(std::cell::RefCell::new(Vec::new()));
    let observed = actions.clone();
    mobile
        .global::<Phone>()
        .on_act(move |action, _| observed.borrow_mut().push(action.to_string()));
    click(window, 327., 172.);
    click(window, 77., 172.);
    click(window, 291., 748.);
    assert_eq!(*actions.borrow(), ["check", "row", "add-picked"]);

    let phone = mobile.global::<Phone>();
    phone.set_page(13);
    slint::platform::update_timers_and_animations();
    key(window, "A");
    assert_eq!(phone.get_query(), "");
    window.take_snapshot().unwrap();
    click(window, 125., 85.);
    key(window, "夜");
    assert_eq!(phone.get_query(), "夜");
    phone.set_page(8);
    slint::platform::update_timers_and_animations();
    actions.borrow_mut().clear();
    key(window, slint::platform::Key::Back);
    assert_eq!(*actions.borrow(), ["back"]);

    phone.set_page(13);
    slint::platform::update_timers_and_animations();
    key(window, "B");
    assert_eq!(phone.get_query(), "夜");
    phone.set_page(8);
    phone.set_dialog("新建歌单".into());
    slint::platform::update_timers_and_animations();
    window.take_snapshot().unwrap();
    click(window, 120., 384.);
    key(window, "A");
    assert_eq!(phone.get_input(), "A");
    phone.set_dialog("".into());
    slint::platform::update_timers_and_animations();
    actions.borrow_mut().clear();
    key(window, slint::platform::Key::Back);
    assert_eq!(*actions.borrow(), ["back"]);
}
