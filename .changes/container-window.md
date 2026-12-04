---
"wry": patch
---

On Linux with X11, the GtkWindow that holds a webview built on an X window, with `build` or `build_as_child`, has a GdkWindow that GDK creates as a child of that X window, in place of the GdkWindow of an X window that GDK did not create, which has no frame clock and made GDK log `_gdk_frame_clock_freeze: assertion 'GDK_IS_FRAME_CLOCK (clock)' failed`. The drop of the webview destroys that GtkWindow and its X window through GTK, so no empty GtkWindow stays.
