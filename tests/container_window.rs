// Copyright 2020-2023 Tauri Programme within The Commons Conservancy
// SPDX-License-Identifier: Apache-2.0
// SPDX-License-Identifier: MIT

//! The GtkWindow that holds a webview built on an X window has a GdkWindow that GDK created, a child of that X window, so it
//! has a frame clock, and GDK logs no critical message when the GtkWindow asks its GdkWindow for a new size. The drop of the
//! webview destroys that GtkWindow and the X window of its GdkWindow through GTK and leaves the X window it was given mapped.
//!
//! The test gives wry a top-level X window, once for a webview that fills it and once for a child webview, makes each webview
//! ask for a size larger than its container, and drops the webviews. It fails on each warning and critical message of GDK and
//! GTK. It runs on the main thread (`harness = false`), as GTK requires, and needs an X display.

#[cfg(target_os = "linux")]
fn main() {
  use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
  };

  use gtk::{gdk, glib, glib::translate::ToGlibPtr, prelude::*};
  use wry::{
    Rect, WebViewBuilder, WebViewExtUnix,
    dpi::{LogicalPosition, LogicalSize},
    raw_window_handle::{
      HandleError, HasWindowHandle, RawWindowHandle, WindowHandle, XlibWindowHandle,
    },
  };
  use x11_dl::xlib::{IsUnmapped, XWindowAttributes, Xlib};

  struct X11Window {
    window: std::ffi::c_ulong,
  }

  impl HasWindowHandle for X11Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
      let handle = RawWindowHandle::Xlib(XlibWindowHandle::new(self.window));
      Ok(unsafe { WindowHandle::borrow_raw(handle) })
    }
  }

  /// Lets GTK handle the pending events, the idle sources among them.
  fn settle() {
    let end = Instant::now() + Duration::from_millis(300);
    while Instant::now() < end {
      while gtk::events_pending() {
        gtk::main_iteration();
      }
      std::thread::sleep(Duration::from_millis(10));
    }
  }

  gtk::init().expect("GTK needs an X display");

  let messages = Arc::new(Mutex::new(Vec::<String>::new()));
  let handlers: Vec<_> = ["Gdk", "Gtk"]
    .into_iter()
    .map(|domain| {
      let sink = messages.clone();
      let handler = glib::log_set_handler(
        Some(domain),
        glib::LogLevels::LEVEL_CRITICAL | glib::LogLevels::LEVEL_WARNING,
        false,
        false,
        move |domain, level, message| {
          sink
            .lock()
            .expect("the message list is not poisoned")
            .push(format!("{domain:?} {level:?}: {message}"))
        },
      );
      (domain, handler)
    })
    .collect();
  let assert_no_messages = |when: &str| {
    let messages = messages.lock().expect("the message list is not poisoned");
    assert!(
      messages.is_empty(),
      "GDK and GTK logged {messages:?} {when}"
    );
  };

  let xlib = Xlib::open().expect("libX11 is loaded");
  let display = gdk::Display::default().expect("GDK has a display");
  let x11_display = unsafe {
    gdkx11::ffi::gdk_x11_display_get_xdisplay(
      display
        .downcast_ref::<gdkx11::X11Display>()
        .expect("the display of GDK is an X11 display")
        .to_glib_none()
        .0,
    )
  } as *mut x11_dl::xlib::Display;

  let host = unsafe {
    let root = (xlib.XDefaultRootWindow)(x11_display);
    let window = (xlib.XCreateSimpleWindow)(x11_display, root, 0, 0, 400, 300, 0, 0, 0);
    (xlib.XMapWindow)(x11_display, window);
    (xlib.XSync)(x11_display, 0);
    X11Window { window }
  };

  // The child X windows of `window`.
  let children = |window: std::ffi::c_ulong| -> Vec<std::ffi::c_ulong> {
    let (mut root, mut parent) = (0, 0);
    let mut list = std::ptr::null_mut();
    let mut count = 0;
    let read = unsafe {
      (xlib.XQueryTree)(
        x11_display,
        window,
        &mut root,
        &mut parent,
        &mut list,
        &mut count,
      )
    };
    assert_ne!(read, 0, "the X window {window} has no tree");
    if list.is_null() {
      return Vec::new();
    }
    let children = unsafe { std::slice::from_raw_parts(list, count as usize) }.to_vec();
    unsafe { (xlib.XFree)(list.cast()) };
    children
  };

  // Checks the container of `webview` and returns the GtkWindow and the X window of its GdkWindow.
  let check_container = |name: &str, webview: &wry::WebView| -> (glib::WeakRef<gtk::Window>, u64) {
    let window: gtk::Window = webview
      .webview()
      .toplevel()
      .expect("the webview has a toplevel widget")
      .downcast()
      .expect("the toplevel widget of the webview is a GtkWindow");
    let gdk_window = window.window().expect("the GtkWindow is realized");
    assert_ne!(
      gdk_window.window_type(),
      gdk::WindowType::Foreign,
      "the GdkWindow of the GtkWindow of the {name} is the GdkWindow of an X window that GDK did not create"
    );
    assert!(
      gdk_window.frame_clock().is_some(),
      "the GdkWindow of the GtkWindow of the {name} has no frame clock"
    );
    let xid = gdk_window
      .downcast_ref::<gdkx11::X11Window>()
      .expect("the GdkWindow is an X11 window")
      .xid();
    assert!(
      children(host.window).contains(&xid),
      "the X window of the GtkWindow of the {name} is not a child of the X window given to wry"
    );

    // the webview asks for a size larger than its container, so the GtkWindow asks its GdkWindow for a new size
    webview.webview().set_size_request(800, 600);
    window.check_resize();
    settle();
    assert_no_messages(&format!("when the {name} asked for a larger size"));
    println!("the GtkWindow of the {name} has a GdkWindow of its own with a frame clock");
    (window.downgrade(), xid)
  };

  let filled = WebViewBuilder::new()
    .with_html("<p>filled</p>")
    .build(&host)
    .expect("the webview that fills the X window is created");
  settle();
  let filled_container = check_container("webview that fills the X window", &filled);

  let child = WebViewBuilder::new()
    .with_html("<p>child</p>")
    .with_bounds(Rect {
      position: LogicalPosition::new(10, 10).into(),
      size: LogicalSize::new(100, 100).into(),
    })
    .build_as_child(&host)
    .expect("the child webview is created");
  settle();
  let child_container = check_container("child webview", &child);

  drop(child);
  drop(filled);
  settle();
  assert_no_messages("when the webviews were dropped");

  for (name, (window, xid)) in [
    ("child webview", child_container),
    ("webview that fills the X window", filled_container),
  ] {
    assert!(
      window.upgrade().is_none(),
      "the GtkWindow of the {name} still exists after the drop"
    );
    assert!(
      !children(host.window).contains(&xid),
      "the X window of the GtkWindow of the {name} still exists after the drop"
    );
  }
  println!("dropping the webviews destroyed their GtkWindows and the X windows of them");

  let mut attributes: XWindowAttributes = unsafe { std::mem::zeroed() };
  let read = unsafe { (xlib.XGetWindowAttributes)(x11_display, host.window, &mut attributes) };
  assert_ne!(read, 0, "the X window given to wry no longer exists");
  assert_ne!(
    attributes.map_state, IsUnmapped,
    "dropping the webviews unmapped the X window given to wry"
  );
  println!("dropping the webviews left the X window given to wry mapped");

  for (domain, handler) in handlers {
    glib::log_remove_handler(Some(domain), handler);
  }
  unsafe { (xlib.XDestroyWindow)(x11_display, host.window) };
}

#[cfg(not(target_os = "linux"))]
fn main() {}
