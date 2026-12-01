use super::*;
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{LogicalPosition, LogicalSize, Window};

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

    window.set_size(LogicalSize::new(860., 560.));
    window.take_snapshot().unwrap();
    click(window, 826., 520.);
    window.take_snapshot().unwrap();
    click(window, 826., 426.);
    let adjusted = ui.get_volume();
    assert!((0.1..0.9).contains(&adjusted) && adjusted != previous);
}
