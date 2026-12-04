// Copyright 2020-2023 Tauri Programme within The Commons Conservancy
// SPDX-License-Identifier: Apache-2.0
// SPDX-License-Identifier: MIT

//! The GtkWindow that wry makes around an X window it is given is the widget of that window: `gtk_main_do_event` delivers an
//! event of the window to the GtkWindow, so a focus change makes the GtkWindow active and a key press reaches its widgets.
//!
//! The test gives wry a top-level X window, once for a webview that fills it and once for a child webview, sends a focus change
//! and a key press of the GdkWindow of each GtkWindow through `gtk_main_do_event`, and then drops the webviews: the drop
//! unregisters each GtkWindow, so its close does not destroy the GdkWindow, which would end the process with an X error for the
//! destroyed X window of the child webview, and the X window it was given stays mapped. It runs on the main thread
//! (`harness = false`), as GTK requires, and needs an X display.

#[cfg(target_os = "linux")]
fn main() {
  use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
  };

  use gtk::{
    gdk, glib,
    glib::translate::{ToGlibPtr, ToGlibPtrMut},
    prelude::*,
  };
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

  /// The GtkWindow that holds `webview` and the GdkWindow of that GtkWindow.
  fn gtk_window_of(webview: &wry::WebView) -> (gtk::Window, gdk::Window) {
    let toplevel = webview
      .webview()
      .toplevel()
      .expect("the webview has a toplevel widget");
    let window: gtk::Window = toplevel
      .downcast()
      .expect("the toplevel widget of the webview is a GtkWindow");
    let gdk_window = window.window().expect("the GtkWindow is realized");
    (window, gdk_window)
  }

  /// The keyboard of the seat of the display of `gdk_window`, which a native event carries.
  fn keyboard(gdk_window: &gdk::Window) -> gdk::Device {
    let seat = gdk_window
      .display()
      .default_seat()
      .expect("the display has a seat");
    seat.keyboard().expect("the seat has a keyboard")
  }

  /// Sends a focus change into `gdk_window` through `gtk_main_do_event`, as a native host does when it makes the window the
  /// key window.
  fn send_focus_in(gdk_window: &gdk::Window) {
    let mut event = gdk::Event::new(gdk::EventType::FocusChange);
    event.set_device(Some(&keyboard(gdk_window)));
    unsafe {
      let raw: *mut gdk::ffi::GdkEvent = event.to_glib_none_mut().0;
      // gdk_event_free releases this reference
      (*raw).focus_change.window = gdk_window.to_glib_full();
      (*raw).focus_change.send_event = 1;
      (*raw).focus_change.in_ = 1;
    }
    gtk::main_do_event(&mut event);
  }

  /// Sends a press of the key `a` into `gdk_window` through `gtk_main_do_event`.
  fn send_key_press(gdk_window: &gdk::Window) {
    let mut event = gdk::Event::new(gdk::EventType::KeyPress);
    event.set_device(Some(&keyboard(gdk_window)));
    unsafe {
      let raw: *mut gdk::ffi::GdkEvent = event.to_glib_none_mut().0;
      (*raw).key.window = gdk_window.to_glib_full();
      (*raw).key.send_event = 1;
      (*raw).key.keyval = *gdk::keys::constants::a;
    }
    gtk::main_do_event(&mut event);
  }

  /// Checks that the GtkWindow of `webview` receives the focus change and the key press of its GdkWindow.
  fn check_events(name: &str, webview: &wry::WebView) {
    let (window, gdk_window) = gtk_window_of(webview);
    assert!(
      !window.is_active(),
      "the GtkWindow of the {name} is active before the focus change"
    );
    send_focus_in(&gdk_window);
    assert!(
      window.is_active(),
      "the focus change of the GdkWindow did not make the GtkWindow of the {name} active"
    );

    let presses = Rc::new(Cell::new(0));
    let handler = window.connect_key_press_event({
      let presses = presses.clone();
      move |_, _| {
        presses.set(presses.get() + 1);
        glib::Propagation::Stop
      }
    });
    send_key_press(&gdk_window);
    window.disconnect(handler);
    assert_eq!(
      presses.get(),
      1,
      "the key press of the GdkWindow did not reach the GtkWindow of the {name}"
    );
    println!("the GtkWindow of the {name} received the focus change and the key press");
  }

  gtk::init().expect("GTK needs an X display");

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

  let filled = WebViewBuilder::new()
    .with_html("<p>filled</p>")
    .build(&host)
    .expect("the webview that fills the X window is created");
  settle();
  check_events("webview that fills the X window", &filled);

  let child = WebViewBuilder::new()
    .with_html("<p>child</p>")
    .with_bounds(Rect {
      position: LogicalPosition::new(0, 0).into(),
      size: LogicalSize::new(100, 100).into(),
    })
    .build_as_child(&host)
    .expect("the child webview is created");
  settle();
  check_events("child webview", &child);

  drop(child);
  drop(filled);
  settle();

  let mut attributes: XWindowAttributes = unsafe { std::mem::zeroed() };
  let read = unsafe { (xlib.XGetWindowAttributes)(x11_display, host.window, &mut attributes) };
  assert_ne!(read, 0, "the X window given to wry no longer exists");
  assert_ne!(
    attributes.map_state, IsUnmapped,
    "dropping the webviews unmapped the X window given to wry"
  );
  println!("dropping the webviews left the X window given to wry mapped");

  unsafe { (xlib.XDestroyWindow)(x11_display, host.window) };
}

#[cfg(not(target_os = "linux"))]
fn main() {}
