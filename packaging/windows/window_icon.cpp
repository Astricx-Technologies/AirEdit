// Give the native caption and task switcher their own sizes from resource 1.
// Fl_Window::icons copies both handles before returning.
#define NOMINMAX
#include <windows.h>
#include <FL/Fl_Window.H>

extern "C" bool airedit_window_icons(Fl_Window *window) {
    auto load = [](int width, int height) {
        return reinterpret_cast<HICON>(LoadImageW(GetModuleHandleW(nullptr),
            MAKEINTRESOURCEW(1), IMAGE_ICON, GetSystemMetrics(width),
            GetSystemMetrics(height), 0));
    };
    HICON large = load(SM_CXICON, SM_CYICON);
    HICON small = load(SM_CXSMICON, SM_CYSMICON);
    if (large && small) {
        window->icons(reinterpret_cast<Fl_Window::HICON>(large),
                      reinterpret_cast<Fl_Window::HICON>(small));
    }
    if (large) DestroyIcon(large);
    if (small) DestroyIcon(small);
    return large && small;
}
