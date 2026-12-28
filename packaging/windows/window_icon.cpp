// Give the native caption and task switcher their own sizes from resource 1.
// Fl_Window::icons copies both handles before returning.
#define NOMINMAX
#include <windows.h>
#include <FL/Fl_Window.H>

// System metrics always refer to the primary monitor. Once the HWND
// exists, select both icon sizes at its own DPI. Older Windows versions
// without per-window metrics keep the system sizes.
extern "C" unsigned airedit_window_icons(Fl_Window *window, HWND hwnd, unsigned previous) {
    using Dpi = UINT (WINAPI *)(HWND);
    using Metric = int (WINAPI *)(int, UINT);
    static const auto user = GetModuleHandleW(L"user32.dll");
    static const auto resolution = reinterpret_cast<Dpi>(GetProcAddress(user, "GetDpiForWindow"));
    static const auto metric = reinterpret_cast<Metric>(GetProcAddress(user, "GetSystemMetricsForDpi"));
    unsigned dpi = hwnd && resolution && metric ? resolution(hwnd) : 0;
    if ((dpi ? dpi : 1) == previous) return previous;
    auto pixels = [dpi](int kind) {
        return dpi ? metric(kind, dpi) : GetSystemMetrics(kind);
    };
    auto load = [pixels](int width, int height) {
        return reinterpret_cast<HICON>(LoadImageW(GetModuleHandleW(nullptr),
            MAKEINTRESOURCEW(1), IMAGE_ICON, pixels(width),
            pixels(height), 0));
    };
    HICON large = load(SM_CXICON, SM_CYICON);
    HICON small = load(SM_CXSMICON, SM_CYSMICON);
    if (large && small) {
        window->icons(reinterpret_cast<Fl_Window::HICON>(large),
                      reinterpret_cast<Fl_Window::HICON>(small));
    }
    if (large) DestroyIcon(large);
    if (small) DestroyIcon(small);
    return large && small ? (dpi ? dpi : 1) : 0;
}
