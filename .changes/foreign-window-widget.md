---
"wry": patch
---

On Linux with X11, the GtkWindow that holds a webview built on an X window is registered as the widget of the GdkWindow of that X window, so `gtk_main_do_event` delivers the focus changes and the key events of that window to the GtkWindow. The drop of the webview unregisters it before it closes the GtkWindow, so the close does not destroy the X window.
