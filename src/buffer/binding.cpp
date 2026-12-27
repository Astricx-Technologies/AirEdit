// A widget rebind is not a document edit. FLTK's public setter copies all
// outgoing text and scans both documents to simulate deletion and insertion.
// Seed the hard line count and rebuild just the visible rows on attachment.
//
// This file is compiled against fltk-sys's own headers. Recheck the display
// invariants when updating the toolkit. No subclass casts or layout offsets.
#if defined(_WIN32) && !defined(NOMINMAX)
#define NOMINMAX
#endif
#include <FL/Fl.H>
#include <FL/Fl_Text_Editor.H>
#include <FL/Fl_Scrollbar.H>
#ifdef __APPLE__
#include <FL/Fl_Input_.H>
#endif
#include <FL/fl_draw.H>
#include <algorithm>
#include <climits>
#include <cmath>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <cfltk/cfl_lock.h>

#ifdef AIREDIT_VIEWPORT
extern "C" void airedit_draw_variable(Fl_Text_Editor *, int, int);
extern "C" int airedit_viewport_pitch(Fl_Text_Editor *editor);
#else
static void airedit_draw_variable(Fl_Text_Editor *, int, int) {}
static int airedit_viewport_pitch(Fl_Text_Editor *) { return 0; }
#endif

namespace {
// The pinned toolkit coalesces an insertion following a deletion, even
// for an explicit command on an empty document. Park just the current
// action in an empty toolkit buffer. The native history lists, document
// bytes, selections and callbacks always stay with the editor.
struct UndoBoundary : Fl_Text_Buffer {
    static bool exchange(Fl_Text_Buffer& editor, Fl_Text_Buffer& spare) {
        if (!Fl::abi_check() || spare.length() || !(spare.*&UndoBoundary::mCanUndo) ||
            !(editor.*&UndoBoundary::mCanUndo)) return false;
        std::swap(editor.*&UndoBoundary::mUndo, spare.*&UndoBoundary::mUndo);
        return true;
    }
};

// FLTK 1.5.23 stores text and a trailing edit gap in one malloc allocation.
// Both allocation and destruction must use the toolkit's C runtime. The
// worker allocates plain bytes only. All FLTK access stays on the UI thread.
struct InitialText : Fl_Text_Buffer {
    static bool adopt(Fl_Text_Buffer& dst, char* data, int length, int capacity) {
        if (!Fl::abi_check() || !data || length <= 0 || capacity <= length ||
            dst.length() || dst.*&InitialText::mCanUndo ||
            dst.*&InitialText::mNModifyProcs || dst.*&InitialText::mNPredeleteProcs ||
            dst.*&InitialText::mPreferredGapSize != 1024 || capacity - length < 1024)
            return false;

        // Only a fresh buffer, before registering callbacks or any edit.
        std::free(dst.*&InitialText::mBuf);
        dst.*&InitialText::mBuf = data;
        dst.*&InitialText::mLength = dst.*&InitialText::mGapStart = length;
        dst.*&InitialText::mGapEnd = capacity;
        return true;
    }
};

#include "wide.hpp"

// On long documents FLTK's proportional thumb can be shorter than the
// rail is wide. Give it a usable target without changing the scroll range
// or the fraction FLTK uses for track clicks, key presses and auto-repeat.
class EditorRail final : public Fl_Scrollbar {
    static constexpr int thumb = 22;

    bool enlarged(int& start, int& track) const {
        const int length = horizontal() ? w() : h();
        const int thickness = horizontal() ? h() : w();
        track = length - 2 * thickness;
        if (box() != FL_FLAT_BOX || !slider() || thickness >= thumb ||
            track < 2 * thumb || maximum() <= minimum() ||
            slider_size() * track >= thumb) return false;
        const double ratio = (value() - minimum()) / (maximum() - minimum());
        start = thickness + int(std::min(1., std::max(0., ratio)) * (track - thumb) + .5);
        return true;
    }

    void draw() override {
        int start, track;
        if (!enlarged(start, track)) return Fl_Scrollbar::draw();
        draw_box();
        if (horizontal())
            draw_box(slider(), x() + start, y(), thumb, h(), selection_color());
        else
            draw_box(slider(), x(), y() + start, w(), thumb, selection_color());
    }

    int handle(int event) override {
        int start, track;
        if ((event != FL_PUSH && event != FL_DRAG) || !enlarged(start, track))
            return Fl_Scrollbar::handle(event);
        const int pos = horizontal() ? Fl::event_x() - x() : Fl::event_y() - y();
        // The expanded target contains the native thumb at every value.
        // Leave page and line presses with the toolkit at the actual scale.
        if (event == FL_PUSH && (pos < start || pos >= start + thumb))
            return Fl_Scrollbar::handle(event);
        Fl_Widget_Tracker alive(this);
        const float original = slider_size();
        const float drag_size = float(thumb) / track;
        slider_size(drag_size);
        const int result = Fl_Scrollbar::handle(event);
        if (!alive.deleted() && slider_size() == drag_size) slider_size(original);
        return result;
    }

public:
    EditorRail() : Fl_Scrollbar(0, 0, 1, 1) {}
};

struct Binding : Fl_Text_Display {
    static void install_rails(Fl_Text_Display& view) {
        if (!Fl::abi_check() || view.buffer() || view.children() != 2) return;
        auto& horizontal = view.*&Binding::mHScrollBar;
        auto& vertical = view.*&Binding::mVScrollBar;
        if (view.child(0) != horizontal || view.child(1) != vertical) return;
        auto* previous = Fl_Group::current();
        Fl_Group::current(&view);
        // Replace both in their original order before fltk-rs takes handles.
        for (auto** slot : {&horizontal, &vertical}) {
            auto* old = *slot;
            auto* bar = new EditorRail;
            bar->type(old->type());
            bar->callback(old->callback(), old->user_data());
            *slot = bar;
            delete old;
        }
        Fl_Group::current(previous);
    }

    // The viewport has already painted the frame and rails.
    // Repaint only a few extra columns for ligatures crossing an edge.
    static void cached_row(Fl_Text_Editor& view, int index, int pitch, int top) {
        if (pitch < 0) {
            airedit_draw_variable(&view, index, top);
            return;
        }
        const auto& area = view.*&Binding::text_area;
        const int height = view.*&Binding::mMaxsize;
        if (!fl_not_clipped(area.x, top, area.w, height)) return;
        const int scroll = view.*&Binding::mHorizOffset;
        const int skip = std::max(0, scroll / pitch - 8);
        const int n = (view.*&Binding::vline_length)(index);
        if (skip >= n) {
            fl_rectf(area.x, top, area.w, height, view.color());
            return;
        }
        const int pos = (view.*&Binding::mLineStarts)[index] + skip;
        Wide::Run run{pos, std::min(n - skip, area.w / pitch + 18),
                      scroll - skip * pitch, area.x + area.w};
        Wide::apply(view, run, DRAW_LINE, top, run.right);
    }

    static void wide(Fl_Text_Editor& view) {
        const int pitch = airedit_viewport_pitch(&view);
        if (!pitch && !Wide::active(view)) return;
        const auto& area = view.*&Binding::text_area;
        if (area.w <= 0 || area.h <= 0 || view.*&Binding::mMaxsize <= 0) return;
        fl_push_clip(area.x, area.y, area.w, area.h);
        for (int i = 0; i < view.*&Binding::mNVisibleLines; ++i) {
            const int start = (view.*&Binding::mLineStarts)[i];
            if (start < 0) break;
            const int top = area.y + i * (view.*&Binding::mMaxsize);
            if (pitch) {
                cached_row(view, i, pitch, top);
                caret_on_row(view, i);
            } else if (Wide::draw_run(view, start, (view.*&Binding::vline_length)(i), top)) {
                caret_on_row(view, i);
            }
        }
        fl_pop_clip();
    }

    // Repaint through FLTK so font metrics, horizontal scrolling and native
    // selection stay identical to the surrounding lines. Touch only this
    // row, without allocating a byte of style data per document byte.
    static void shade(Fl_Text_Editor& view, int line, Fl_Color paper) {
        if (!Fl::abi_check() || !view.buffer() || view.*&Binding::mContinuousWrap)
            return;
        const int index = line + 1 - view.scroll_row();
        const int rows = view.*&Binding::mNVisibleLines;
        const int *starts = view.*&Binding::mLineStarts;
        if (index < 0 || index >= rows || starts[index] < 0) return;
        const auto& area = view.*&Binding::text_area;
        const int height = view.*&Binding::mMaxsize;
        const int y = area.y + index * height;
        if (height <= 0 || area.w <= 0 || y >= area.y + area.h) return;
        fl_push_clip(area.x, area.y, area.w, area.h);
        const Fl_Color original = view.color();
        view.color(paper);
        if (const int pitch = airedit_viewport_pitch(&view)) {
            cached_row(view, index, pitch, y);
        } else {
            (view.*&Binding::draw_vline)(index, area.x, area.x + area.w, 0, INT_MAX);
            if (Wide::active(view))
                Wide::draw_run(view, starts[index], (view.*&Binding::vline_length)(index), y);
        }
        view.color(original);

        caret_on_row(view, index);
        fl_pop_clip();
    }

    static void caret_on_row(Fl_Text_Editor& view, int index) {
        const int *starts = view.*&Binding::mLineStarts;
        const int rows = view.*&Binding::mNVisibleLines;
        const int y = (view.*&Binding::text_area).y + index * (view.*&Binding::mMaxsize);
        const int caret = view.insert_position();
        if (view.*&Binding::mCursorOn && Fl::focus() == &view &&
            caret >= starts[index] && (index + 1 == rows ||
            starts[index + 1] < 0 || caret < starts[index + 1])) {
            int x, top, start, end;
            if (view.buffer()->selection_position(&start, &end) &&
                caret >= start && caret <= end && !Fl::compose_state) return;
            const int pitch = airedit_viewport_pitch(&view);
            if (pitch) {
                const int col = caret - starts[index];
                const int width = pitch > 0 ? col * pitch :
                    Wide::measure(view, starts[index], col, -1 - pitch);
                x = (view.*&Binding::text_area).x - (view.*&Binding::mHorizOffset) + width;
                top = y;
            } else if (!view.position_to_xy(caret, &x, &top) || top != y) return;
            (view.*&Binding::draw_cursor)(x, top);
        }
    }

    // Gutter labels need line offsets, never a horizontal hit test.
    static bool rows(Fl_Text_Display& view, int& first, int& last) {
        if (!Fl::abi_check() || !view.buffer() || view.*&Binding::mNVisibleLines < 1)
            return false;
        first = view.*&Binding::mFirstChar;
        last = view.*&Binding::mLastChar;
        return first >= 0 && last >= first && last <= view.buffer()->length();
    }

    // FLTK indexes its usual style buffer by absolute byte. For large files
    // use the same layout engine on just the visible bytes. The caller sends
    // one style per UTF-8 byte with no ownership transfer.
    static bool bounds(Fl_Text_Display& view, int& first, int& end) {
        if (!Fl::abi_check() || !view.buffer() || !view.style_buffer() ||
            !(view.*&Binding::mStyleTable) || view.*&Binding::mNStyles < 16 ||
            view.*&Binding::mNVisibleLines < 1 || !(view.*&Binding::mLineStarts))
            return false;
        return rows(view, first, end) && end > first && end - first <= 65536;
    }

    // Swap only for handle_vline, which reads from these two buffers using
    // relative offsets. Never attach, detach or deliver modification callbacks
    // to the live editor. Restore the document before measuring the caret.
    struct Slice {
        Fl_Text_Display& view;
        Fl_Text_Buffer *source, *styles;
        Slice(Fl_Text_Display& v, Fl_Text_Buffer& t, Fl_Text_Buffer& s)
            : view(v), source(v.buffer()), styles(v.style_buffer()) {
            view.*&Binding::mBuffer = &t;
            view.*&Binding::mStyleBuffer = &s;
        }
        ~Slice() {
            view.*&Binding::mBuffer = source;
            view.*&Binding::mStyleBuffer = styles;
        }
    };

    static bool paint(Fl_Text_Display& view, int offset, const char* colors, int length) {
        int first, end;
        if (!colors || !bounds(view, first, end) || first != offset || end-first != length)
            return false;
        auto *source = view.buffer();
        Fl_Text_Buffer text(length), styles(length);
        text.canUndo(0);
        styles.canUndo(0);
        text.tab_distance(source->tab_distance());
        text.copy(source, first, end, 0);
        styles.append(colors, length);
        int start, stop;
        if (source->selection_position(&start, &stop) && stop > first && start < end)
            text.select(std::max(start, first)-first, std::min(stop, end)-first);
        if (source->secondary_selection_position(&start, &stop) && stop > first && start < end)
            text.secondary_select(std::max(start, first)-first, std::min(stop, end)-first);
        if (source->highlight_position(&start, &stop) && stop > first && start < end)
            text.highlight(std::max(start, first)-first, std::min(stop, end)-first);

        const auto& area = view.*&Binding::text_area;
        const int height = view.*&Binding::mMaxsize;
        const int rows = view.*&Binding::mNVisibleLines;
        const int *starts = view.*&Binding::mLineStarts;
        if (height <= 0 || area.w <= 0 || area.h <= 0) return false;
        fl_push_clip(area.x, area.y, area.w, area.h);
        for (int i = 0; i < rows; ++i) {
            const int top = area.y + i*height;
            if (top >= area.y + area.h || starts[i] < first) break;
            if (!fl_not_clipped(area.x, top, area.w, height)) continue;
            const int n = (view.*&Binding::vline_length)(i);
            if (n <= 0 || n > end - starts[i]) continue;
            const int relative = starts[i] - first;
            // Skip plain rows that the normal draw pass already painted.
            if (std::all_of(colors+relative, colors+relative+n,
                            [](char style) { return style == 'A'; })) continue;
            Slice local(view, text, styles);
            (view.*&Binding::handle_vline)(DRAW_LINE, relative, n, 0, INT_MAX,
                top, top+height, area.x, area.x+area.w);
            if (Wide::active(view)) Wide::draw_run(view, relative, n, top);
        }
        const int caret = view.insert_position();
        if (view.*&Binding::mCursorOn && Fl::focus() == &view && caret >= first && caret <= end) {
            int x, y;
            if ((!source->selection_position(&start, &stop) ||
                caret < start || caret > stop || Fl::compose_state) &&
                view.position_to_xy(caret, &x, &y))
                (view.*&Binding::draw_cursor)(x, y);
        }
        fl_pop_clip();
        return true;
    }

    static void replace(Fl_Text_Display& view, Fl_Text_Buffer* next, int breaks) {
        // At-bounds wrap recalculates soft breaks at draw time, after
        // scrollbar and font metrics are known. Fixed-width wrap does not.
        if (!Fl::abi_check() || view.*&Binding::mNVisibleLines < 1 ||
            (view.*&Binding::mContinuousWrap &&
             (view.*&Binding::mWrapMarginPix || (view.*&Binding::text_area).w <= 0))) {
            view.buffer(next);
            return;
        }

        if (auto* old = view.buffer()) {
            old->remove_modify_callback(buffer_modified_cb, &view);
            old->remove_predelete_callback(buffer_predelete_cb, &view);
        }
        // Reset the viewport before its owner restores a saved caret/scroll.
        // A display may be reused after a detach with a different document.
        view.*&Binding::mBuffer = nullptr;
        view.*&Binding::mNBufferLines = 0;
        view.*&Binding::mFirstChar = view.*&Binding::mLastChar = 0;
        view.*&Binding::mCursorPos = 0;
        view.*&Binding::mCursorToHint = view.*&Binding::mCursorPreferredXPos = -1;
        view.*&Binding::mTopLineNum = view.*&Binding::mAbsTopLineNum = 1;
        view.*&Binding::mHorizOffset = 0;
        view.*&Binding::mSuppressResync = 0;
        view.*&Binding::mNLinesDeleted = 0;
        view.*&Binding::display_insert_position_hint = 0;
        view.*&Binding::damage_range1_start = view.*&Binding::damage_range1_end = -1;
        view.*&Binding::damage_range2_start = view.*&Binding::damage_range2_end = -1;
        view.*&Binding::mTopLineNumHint = 1;
        view.*&Binding::mHorizOffsetHint = 0;
        int *starts = view.*&Binding::mLineStarts;
        const int rows = view.*&Binding::mNVisibleLines;
        starts[0] = 0;
        for (int i = 1; i < rows; ++i) starts[i] = -1;

        if (next) {
            if (breaks < 0 || breaks > next->length()) {
                view.buffer(next);
                return;
            }
            view.*&Binding::mBuffer = next;
            // A wrapped view uses this lower bound only until the pending
            // recalc_display() updates the extent using the real width.
            view.*&Binding::mNBufferLines = breaks;
            next->add_modify_callback(buffer_modified_cb, &view);
            next->add_predelete_callback(buffer_predelete_cb, &view);
            (view.*&Binding::calc_line_starts)(0, rows - 1);
            (view.*&Binding::calc_last_char)();
        }
        view.display_needs_recalc();
    }
};
}

#ifdef __APPLE__
// AppKit's Edit menu can consume Command-Z before FLTK's input handler.
// Claim the command even at an empty undo boundary or in a read-only box.
// FLTK owns this stack and delivers its usual change callback for each edit.
extern "C" bool airedit_menu_field_history(bool redo) {
    auto *field = dynamic_cast<Fl_Input_ *>(Fl::focus());
    if (!field) return false;
    if (field->active_r() && !field->readonly()) {
        if (redo) field->redo();
        else field->undo();
    }
    return true;
}
#endif

extern "C" int airedit_wide_hit(Fl_Text_Editor *editor, int x, int y, bool cursor) {
    int pos = -1;
    LOCK(pos = Wide::hit(*editor, x, y, cursor));
    return pos;
}

extern "C" bool airedit_wide_pointer(Fl_Text_Editor *editor, int pos, bool drag) {
    bool handled = false;
    LOCK(handled = Wide::pointer(*editor, pos, drag));
    return handled;
}

extern "C" void airedit_paint_wide(Fl_Text_Editor *editor) {
    LOCK(Binding::wide(*editor));
}

extern "C" bool airedit_visible_rows(Fl_Text_Editor *editor, int *first, int *last) {
    bool ready = false;
    LOCK(ready = Binding::rows(*editor, *first, *last));
    return ready;
}

extern "C" bool airedit_visible_bounds(Fl_Text_Editor *editor, int *first, int *end) {
    bool ready = false;
    LOCK(ready = Binding::bounds(*editor, *first, *end));
    return ready;
}

extern "C" bool airedit_paint_visible(Fl_Text_Editor *editor, int first, const char* colors, int length) {
    bool drawn = false;
    LOCK(drawn = Binding::paint(*editor, first, colors, length));
    return drawn;
}

extern "C" void airedit_shade_line(Fl_Text_Editor *editor, int line, Fl_Color paper) {
    LOCK(Binding::shade(*editor, line, paper));
}

extern "C" void airedit_install_rails(Fl_Text_Editor *editor) {
    LOCK(Binding::install_rails(*editor));
}

// Ignore focus, keyboard and pointer events without recoloring the last
// complete frame as a disabled control during a background operation.
extern "C" void airedit_display_only(Fl_Text_Editor *editor, bool locked) {
    LOCK(locked ? editor->set_output() : editor->clear_output());
}

extern "C" void airedit_bind_indexed(Fl_Text_Editor *editor,
                                      Fl_Text_Buffer *next, int breaks) {
    LOCK(Binding::replace(*editor, next, breaks));
}

// Count hard breaks on the worker before the new edit buffer is attached.
// The input is a borrowed UTF-8 slice, not a zero-terminated string.
extern "C" int airedit_count_lines(const char* text, int length) {
    return static_cast<int>(std::count(text, text + length, '\n'));
}

extern "C" char* airedit_allocate_text(int capacity) {
    return static_cast<char*>(std::calloc(capacity, 1));
}

extern "C" char* airedit_resize_text(char* data, int capacity) {
    return static_cast<char*>(std::realloc(data, capacity));
}

extern "C" void airedit_release_text(char* data) {
    std::free(data);
}

extern "C" bool airedit_adopt_text(Fl_Text_Buffer* dst, char* data, int length, int capacity) {
    bool accepted = false;
    LOCK(accepted = InitialText::adopt(*dst, data, length, capacity));
    return accepted;
}

extern "C" bool airedit_exchange_undo(Fl_Text_Buffer* editor, Fl_Text_Buffer* spare) {
    bool exchanged = false;
    LOCK(exchanged = UndoBoundary::exchange(*editor, *spare));
    return exchanged;
}
