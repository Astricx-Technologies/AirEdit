// Use the toolkit's actual text origin for precise scrolling. Cursor hit
// testing, syntax, selection, folding and input methods all use this origin.
// The document and its offsets never acquire spacer characters.
#include <FL/Fl.H>
#include <FL/Fl_Text_Editor.H>
#include <FL/Fl_Scrollbar.H>
#include <FL/fl_draw.H>
#include <cfltk/cfl_lock.h>
#include <cfltk/cfl_widget.hpp>
#include <algorithm>
#include <array>
#include <climits>
#include <cmath>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <vector>
#ifdef __APPLE__
#include <CoreText/CoreText.h>
#include <FL/Fl_Graphics_Driver.H>
#endif

namespace {
#include "wide.hpp"
#ifdef __APPLE__
#include "plain_font.hpp"
#endif

using Editor = Widget_Derived<Fl_Text_Editor>;
class Viewport final : public Editor {
    int requested = 0; // integral logical points within the first visible row
    int row = 1;
    int applied = 0;
    bool extra = false;
    bool local_insert = false;
    bool paint_callback = false;
    int wide_pitch = 0;
    int fixed_pitch = 0, fixed_first = -1, fixed_last = -1;

    // No document bytes are cached. Positions are valid only until FLTK
    // requests fresh layout (including an edit, rebind or style refresh).
    struct Anchor {
        int first = -1, length = 0, scroll = 0, width = 0;
        Wide::Run run{};
        int extent = 0;
    };
    std::vector<Anchor> anchors;

    // FLTK updates the hard-line index synchronously in buffer_modified_cb.
    // Keep the geometry from a complete, unwrapped toolkit layout.
    struct Layout {
        Fl_Text_Buffer *source = nullptr;
        std::array<int, 9> metrics;
        int x, y, w, h, font, size, height;
    } layout{};

    Layout geometry() {
        return {buffer(), {mLineNumWidth,
            scrollbar_width() ? scrollbar_width() : Fl::scrollbar_size(),
            int(scrollbar_align()), int(box()), buffer()->tab_distance(),
            mTopLineNum, mFirstChar, mNVisibleLines, mNBufferLines},
            x(), y(), w(), h(), textfont(), textsize(), mMaxsize};
    }

    bool reuse_layout(bool& refresh) {
        if (requested || applied || layout.source != buffer() ||
            layout.metrics != geometry().metrics) return false;
        int height = fl_height(textfont(), textsize());
        for (int i = 0; i < mNStyles; ++i)
            height = std::max(height, fl_height(mStyleTable[i].font, mStyleTable[i].size));
        const int dx = x() - layout.x, dy = y() - layout.y;
        const int dw = w() - layout.w, dh = h() - layout.h;
        if (!dx && !dy && !dw && !dh && height == layout.height &&
            textfont() == layout.font && textsize() == layout.size) return true;

        // For a short file with very wide records every row is already
        // indexed. Only resize the trailing empty slots if all rows still
        // fit and the same bottom scrollbar remains. Otherwise FLTK lays
        // out the viewport and handles changes of scrollbar visibility.
        if (mVScrollBar->visible() || (scrollbar_align() & FL_ALIGN_TOP) ||
            height <= 0 || text_area.w + dw <= 0 || text_area.h + dh <= 0 ||
            mFirstChar || mLastChar != buffer()->length() || mTopLineNum != 1 ||
            mNBufferLines + 1 >= mNVisibleLines) return false;
        const int rows = (text_area.h + dh + height - 1) / height;
        if (rows <= mNBufferLines + 1) return false;
        if (rows != mNVisibleLines) {
            auto *starts = new int[rows];
            std::copy_n(mLineStarts, mNBufferLines + 1, starts);
            std::fill(starts + mNBufferLines + 1, starts + rows, -1);
            delete[] mLineStarts;
            mLineStarts = starts;
            mNVisibleLines = rows;
        }
        mMaxsize = height;
        text_area.x += dx;
        text_area.y += dy;
        text_area.w += dw;
        text_area.h += dh;
        if (dx || dy || dw || dh)
            mHScrollBar->resize(mHScrollBar->x() + dx, mHScrollBar->y() + dy + dh,
                                mHScrollBar->w() + dw, mHScrollBar->h());
        update_v_scrollbar();
        layout = geometry();
        anchors.clear();
        fixed_pitch = 0;
        refresh = true;
        return true;
    }

    // Recompute only the horizontal range for a stable, wide viewport.
    // Leave any change in vertical visibility or geometry to FLTK.
    bool refresh_horizontal(int longest, int pitch, bool fixed) {
        if (longest <= text_area.w || mHorizOffsetHint < 0) return false;
        int offset = std::min(mHorizOffsetHint, longest - text_area.w);
        if (display_insert_position_hint) {
            int index;
            const int caret = insert_position();
            if (caret < mFirstChar || caret > mLastChar ||
                !position_to_line(caret, &index) || index < 0 ||
                index >= mNVisibleLines - 1 || mLineStarts[index] < 0 ||
                (index + 1) * mMaxsize > text_area.h) return false;
            int col = caret - mLineStarts[index];
            if (col < 0 || col > vline_length(index)) return false;
            const int width = fixed ? pitch * col :
                Wide::measure(*this, mLineStarts[index], col, pitch);
            if (width < 0 || width > longest) return false;
            offset = std::clamp(offset, std::max(0, width - text_area.w), width);
            if (offset > longest - text_area.w) return false;
        }
        mHorizOffsetHint = mHorizOffset = offset;
        mHScrollBar->value(offset, text_area.w, 0, longest);
        display_insert_position_hint = 0;
        display_needs_recalc_ = false;
        return true;
    }

    bool variable_rows(bool layout_changed, int pitch) {
        anchors.resize(mNVisibleLines);
        if (layout_changed) {
            int longest = 0;
            for (int i = 0; i < mNVisibleLines && mLineStarts[i] >= 0; ++i) {
                const int first = mLineStarts[i], n = vline_length(i);
                if (n < 0 || n > buffer()->length() - first) return false;
                auto& anchor = anchors[i];
                anchor.first = -1;
                anchor.extent = Wide::measure(*this, first, n, pitch);
                longest = std::max(longest, anchor.extent);
            }
            if (!refresh_horizontal(longest, pitch, false)) return false;
        }
        if (!Wide::active(*this)) return false;
        for (int i = 0; i < mNVisibleLines && mLineStarts[i] >= 0; ++i) {
            const int first = mLineStarts[i], length = vline_length(i);
            if (length < 512) continue;
            Anchor& a = anchors[i];
            const int dx = mHorizOffset - a.scroll;
            if (a.first == first && a.length == length && a.width == text_area.w &&
                dx >= -768 && dx <= 768 && a.run.delta + dx >= 0) continue;
            Wide::Run run;
            if (!Wide::locate(*this, first, length, run, pitch, a.extent) || run.tail < 0)
                return false;
            a = {first, length, mHorizOffset, text_area.w, run, a.extent};
        }
        return true;
    }

    // Positive values give the verified cell width. A negative value
    // selects native row anchors, zero keeps the ordinary toolkit layout.
    int prepare_rows() {
        if (!paint_callback || !buffer() || !inner_drawer || !super_draw ||
            !super_draw_first || !active_r() || mContinuousWrap || !mLineStarts ||
            !mHScrollBar->visible() || text_area.w <= 0 || mMaxsize <= 0 ||
            mLastChar - mFirstChar < 32768 || mLastChar > buffer()->length())
            return 0;

        const int pitch = Wide::cell_width(*this);
        if (!pitch && mHorizOffsetHint < Wide::threshold) return 0;
        const bool vertical = mTopLineNumHint != mTopLineNum;
        bool refresh = vertical || display_needs_recalc_ || display_insert_position_hint ||
            mHorizOffsetHint != mHorizOffset;
        if ((refresh || (damage() & FL_DAMAGE_ALL)) && !reuse_layout(refresh)) return 0;
        if (vertical) {
            // A thumb move on the same unwrapped grid needs fresh row
            // starts, not the widths of every line we are scrolling away
            // from. Use FLTK's own index and let normal layout handle
            // jumps, caret reveals, wrapping and changes in geometry.
            if (!pitch || display_insert_position_hint || !mVScrollBar->visible() ||
                mTopLineNumHint != mVScrollBar->value() || mTopLineNumHint < 1 ||
                mTopLineNumHint > mNBufferLines + 3 - mNVisibleLines ||
                mNVisibleLines < 2 || mLineStarts[0] != mFirstChar)
                return 0;
            offset_line_starts(mTopLineNumHint);
            update_v_scrollbar();
            layout = geometry();
            anchors.clear();
            fixed_pitch = 0;
            if (mLastChar - mFirstChar < 32768 || mLastChar > buffer()->length())
                return 0;
        }
        // A proportional face still uses measured native glyph runs. Never
        // convert its byte offsets into fixed-width columns.
        if (!pitch) return variable_rows(refresh, 0) ? -1 : 0;
        // No text or geometry has changed during a pure horizontal pan.
        // Never rescan a whole minified file for every wheel event.
        if (!refresh && fixed_pitch == pitch && fixed_first == mFirstChar && fixed_last == mLastChar)
            return pitch;
        int longest = 0;
        for (int i = 0; i < mNVisibleLines && mLineStarts[i] >= 0; ++i) {
            const int n = vline_length(i);
            if (n < 0 || n > buffer()->length() - mLineStarts[i]) return 0;
            longest = std::max(n, longest);
            if (!Wide::printable(buffer(), mLineStarts[i], n))
                return variable_rows(refresh, pitch) ? -1 - pitch : 0;
        }
        if (longest > INT_MAX / pitch) return 0;
        if (refresh) {
            if (!refresh_horizontal(longest * pitch, pitch, true)) return 0;
        } else if (longest * pitch != mHScrollBar->maximum() + text_area.w) return 0;
        fixed_first = mFirstChar;
        fixed_last = mLastChar;
        fixed_pitch = pitch;
        return pitch;
    }

#ifdef __APPLE__
    // Only replace the text pass on a vertical expose. FLTK owns the
    // layout and still paints every full redraw, edit and selection.
    bool prepare_plain(PlainFont& face) {
        if (!paint_callback || !buffer() || !inner_drawer || !super_draw ||
            !super_draw_first || !active_r() || box() != FL_FLAT_BOX ||
            !(damage() & FL_DAMAGE_EXPOSE) || (damage() & ~(FL_DAMAGE_EXPOSE | FL_DAMAGE_CHILD)) ||
            mContinuousWrap || mHorizOffset || mHorizOffsetHint ||
            display_insert_position_hint || mUnfinishedHighlightCB ||
            (mStyleBuffer && mStyleBuffer->length()) || Fl::compose_state ||
            buffer()->selected() || buffer()->secondary_selected() || buffer()->highlight())
            return false;
        if (display_needs_recalc_) {
            display_needs_recalc_ = false;
            recalc_display();
        }
        if ((damage() & FL_DAMAGE_ALL) || !mLineStarts || mMaxsize <= 0 ||
            text_area.w <= 0 || text_area.h <= 0 || mHorizOffset ||
            mLastChar - mFirstChar >= 32768 || mLastChar > buffer()->length())
            return false;
        for (int i = 0; i < mNVisibleLines && mLineStarts[i] >= 0; ++i) {
            const int pos = mLineStarts[i], len = vline_length(i);
            if (len < 0 || len > PlainFont::max_bytes || len > buffer()->length() - pos ||
                (len && buffer()->address(pos) + (len - 1) != buffer()->address(pos + len - 1)) ||
                !Wide::printable(buffer(), pos, len)) return false;
        }
        return face.prepare(textfont(), textsize());
    }

    void draw_plain(PlainFont& face) {
#ifdef AIREDIT_DESKTOP_QA
        ++plain_draws;
#endif
        fl_font(textfont(), textsize());
        const int above = mMaxsize - fl_descent();
        fl_push_clip(text_area.x, text_area.y, text_area.w, text_area.h);
        face.begin(textcolor());
        for (int i = 0; i < mNVisibleLines && mLineStarts[i] >= 0; ++i) {
            const int len = vline_length(i);
            if (len > 0) face.draw(buffer()->address(mLineStarts[i]), len,
                                   text_area.x, text_area.y + i * mMaxsize + above);
        }
        face.end();
        fl_pop_clip();
        int cx, cy;
        if (mCursorOn && Fl::focus() == this && position_to_xy(mCursorPos, &cx, &cy)) {
            fl_push_clip(x(), text_area.y, w(), text_area.h);
            draw_cursor(cx, cy);
            mCursorOldY = cy;
            fl_pop_clip();
        }
    }
#endif

    void draw_body() {
        wide_pitch = prepare_rows();
#ifdef __APPLE__
        PlainFont face;
        const bool plain = !wide_pitch && prepare_plain(face);
#else
        const bool plain = false;
#endif
        if (!wide_pitch && !plain) {
            Editor::draw();
            return;
        }
        // Wide rows are drawn by the Rust callback. Plain rows join the
        // same frame and rail pass before the normal gutter and annotations.
        fl_push_clip(x(), y(), w(), h());
        draw_box();
        draw_child(*mVScrollBar);
        draw_child(*mHScrollBar);
#ifdef __APPLE__
        if (plain) draw_plain(face);
#endif
        draw_line_numbers(true);
        damage_range1_start = damage_range1_end = -1;
        damage_range2_start = damage_range2_end = -1;
        inner_drawer(this, draw_data_);
        wide_pitch = 0;
        fl_pop_clip();
    }

    // A verified single-line edit preserves the hard row count. The
    // buffer callback already updated line offsets. Only keep the layout
    // if the scroll range is unchanged and showing the insertion point
    // would not scroll in either axis.
    bool line_still_fits() {
        if (mContinuousWrap || requested || applied || !buffer() ||
            !display_insert_position_hint || mNVisibleLines < 2 ||
            mHorizOffset || mHorizOffsetHint || mTopLineNumHint != mTopLineNum ||
            !mLineStarts ||
            damage() != (FL_DAMAGE_SCROLL | FL_DAMAGE_CHILD))
            return false;
        int x, y;
        if (mMaxsize <= 0 || !position_to_xy(insert_position(), &x, &y) ||
            x < text_area.x || x >= text_area.x + text_area.w ||
            y < text_area.y || y + mMaxsize > text_area.y + text_area.h)
            return false;
        const int i = (y - text_area.y) / mMaxsize;
        if (i >= mNVisibleLines - 1 || mLineStarts[i] < 0 ||
            measure_vline(i) >= text_area.w) return false;
        // A narrow pane may already have a scrollbar for a different
        // line. Verify that another visible row still reaches that extent.
        // Otherwise let FLTK recompute the maximum and the thumb.
        const double overflow = mHScrollBar->maximum();
        return overflow == 0 || (overflow > 0 && mHScrollBar->visible() &&
            measure_vline(i == 0 ? 1 : 0) == text_area.w + overflow);
    }

    // Layout, scrollbar bounds and explicit jumps use the original FLTK
    // row count. The partial row exists only for painting and hit testing.
    void restore() {
        if (!applied) return;
        text_area.y += applied;
        text_area.h -= applied;
        if (extra) {
            --mNVisibleLines;
            if (buffer()) calc_last_char();
        }
        applied = 0;
        extra = false;
    }

    void place() {
        if (!requested) return;
        if (!buffer() || !mVScrollBar->visible() || row != mTopLineNum ||
            requested >= mMaxsize || text_area.h < 1 || mNVisibleLines < 1 ||
            mTopLineNum >= mVScrollBar->maximum()) {
            requested = 0;
            return;
        }
        applied = requested;
        text_area.y -= applied;
        text_area.h += applied;
        // FLTK allocates ceil(height / pitch) entries. At most one more
        // display row can be uncovered, including when soft-wrapped.
        if (text_area.h > mNVisibleLines * mMaxsize) {
            auto *starts = new int[mNVisibleLines + 1];
            std::copy_n(mLineStarts, mNVisibleLines, starts);
            delete[] mLineStarts;
            mLineStarts = starts;
            ++mNVisibleLines;
            extra = true;
            calc_line_starts(mNVisibleLines - 1, mNVisibleLines - 1);
            calc_last_char();
        }
    }

public:
#ifdef AIREDIT_DESKTOP_QA
    unsigned plain_draws = 0, all_draws = 0;
#endif
    Viewport() : Editor(0, 0, 0, 0, nullptr) {}
    void draw_variable(int i, int top) {
        if (i < 0 || i >= mNVisibleLines) return;
        if (vline_length(i) < 512 || static_cast<size_t>(i) >= anchors.size()) {
            draw_vline(i, text_area.x, text_area.x + text_area.w, 0, INT_MAX);
            return;
        }
        const Anchor& a = anchors[i];
        auto run = a.run;
        const int dx = mHorizOffset - a.scroll;
        run.delta += dx;
        run.right -= dx;
        run.tail_delta += dx;
        Wide::draw_parts(*this, run, top);
    }

    int drawing_pitch() {
        paint_callback = true;
        return wide_pitch;
    }

    bool pan(int top, int horizontal) {
        if (!paint_callback || !buffer() || mContinuousWrap || display_needs_recalc_ ||
            mHorizOffsetHint != mHorizOffset ||
            display_insert_position_hint || mTopLineNumHint != top || mTopLineNum != top ||
            applied != requested || !mHScrollBar->visible() || horizontal < 0 ||
            horizontal > mHScrollBar->maximum() || mLastChar - mFirstChar < 32768 ||
            mHScrollBar->value() != horizontal)
            return false;
        mHorizOffsetHint = mHorizOffset = horizontal;
        damage(FL_DAMAGE_EXPOSE);
        return true;
    }

    int offset() const { return requested; }
    bool wrap_mode_active() const { return mContinuousWrap; }
    void local_insertion() { local_insert = true; }

    void request(int top, int points) {
        local_insert = false;
        // Detaching a buffer can replace the line index synchronously.
        // Remove its partial row while it still belongs to the old text.
        if (top == 0) {
            layout.source = nullptr;
            fixed_pitch = 0;
            anchors.clear();
            restore();
            requested = 0;
            row = 1;
            return;
        }
        row = top;
        if (requested == points) return;
        requested = points;
        damage(FL_DAMAGE_EXPOSE);
    }

    void display_needs_recalc() override {
        fixed_pitch = 0;
        anchors.clear();
        Fl_Text_Editor::display_needs_recalc();
    }

    void recalc_display() override {
        if (local_insert) {
            local_insert = false;
            if (line_still_fits()) {
                display_insert_position_hint = 0;
                return;
            }
        }
        restore();
        const bool reveal = display_insert_position_hint;
        Fl_Text_Editor::recalc_display();
        if (buffer() && !mContinuousWrap && mHScrollBar->visible() &&
            mLastChar - mFirstChar >= 32768)
            layout = geometry();
        else
            layout.source = nullptr;
        // A navigation command can reveal a caret on the clipped top row.
        if (reveal && buffer() && requested) {
            int x, y;
            if (position_to_xy(insert_position(), &x, &y) && y == text_area.y)
                requested = 0;
        }
        place();
    }

    void draw() override {
#ifdef AIREDIT_DESKTOP_QA
        ++all_draws;
#endif
        // A gesture wholly inside the same row doesn't need a new layout.
        // Keep the clip around the Rust gutter, style and markup callbacks too.
        if (!(requested || applied)) {
            draw_body();
            local_insert = false;
            return;
        }
        fl_push_clip(x(), y(), w(), h());
        // A partial frame can paint over FLTK's one-point top margin.
        // On a return to a whole row FL_DAMAGE_EXPOSE paints only the
        // text rectangle. Erase that strip before drawing the next frame.
        if (applied && (damage() & FL_DAMAGE_EXPOSE) && !(damage() & FL_DAMAGE_ALL)) {
            fl_rectf(text_area.x, y(), text_area.w, text_area.y + applied - y(),
                     active_r() ? color() : fl_inactive(color()));
        }
        if (requested != applied && !display_needs_recalc_ && !(damage() & FL_DAMAGE_ALL)) {
            const int delta = requested - applied;
            const int height = text_area.h + delta;
            const int base_rows = mNVisibleLines - int(extra);
            // Reuse the same starts while the last visible row is unchanged.
            if (applied && requested && requested < mMaxsize && row == mTopLineNum &&
                extra == (height > base_rows * mMaxsize)) {
                text_area.y -= delta;
                text_area.h = height;
                applied = requested;
            } else {
                restore();
                place();
            }
        }
        draw_body();
        local_insert = false;
        fl_pop_clip();
    }
};
}

// Keep fltk-rs's standard deletion callback. It owns the Rust event and
// drawing closures. No reference to the empty prototype or its data survives.
extern "C" Fl_Text_Editor *airedit_viewport(Fl_Text_Editor *prototype) {
    static Editor::deleter_fp cleanup = nullptr;
    if (!Fl::abi_check()) return nullptr;
    if (prototype) {
        auto *p = dynamic_cast<Editor *>(prototype);
        if (p && !p->deleter_data_) cleanup = p->deleter;
    }
    if (!cleanup) return nullptr;
    LOCK(auto *view = new Viewport());
    view->deleter = cleanup;
    return view;
}

extern "C" void airedit_draw_variable(Fl_Text_Editor *editor, int index, int top) {
    if (auto *view = dynamic_cast<Viewport *>(editor)) view->draw_variable(index, top);
}

#ifdef AIREDIT_DESKTOP_QA
extern "C" unsigned airedit_viewport_draws(Fl_Text_Editor *editor, bool plain) {
    auto* view = dynamic_cast<Viewport*>(editor);
    return view ? (plain ? view->plain_draws : view->all_draws) : 0;
}
#endif

extern "C" int airedit_viewport_pitch(Fl_Text_Editor *editor) {
    auto *view = dynamic_cast<Viewport *>(editor);
    return view ? view->drawing_pitch() : 0;
}

extern "C" bool airedit_viewport_pan(Fl_Text_Editor *editor, int top, int horizontal) {
    auto *view = dynamic_cast<Viewport *>(editor);
    return view && view->pan(top, horizontal);
}

extern "C" int airedit_viewport_offset(Fl_Text_Editor *editor) {
    auto *view = dynamic_cast<Viewport *>(editor);
    return view ? view->offset() : -1;
}

extern "C" void airedit_viewport_request(Fl_Text_Editor *editor, int top, int points) {
    if (auto *view = dynamic_cast<Viewport *>(editor)) view->request(top, points);
}

extern "C" void airedit_local_insertion(Fl_Text_Editor *editor) {
    if (auto *view = dynamic_cast<Viewport *>(editor)) view->local_insertion();
}

// An unmarked insertText: outside a key event flushes immediately on
// Cocoa. Run the same base handler here so Rust can validate and narrow
// damage before that flush. Never re-enter the Rust event closure.
extern "C" bool airedit_palette_key(Fl_Text_Editor *editor) {
    if (auto *view = dynamic_cast<Viewport *>(editor); view && !view->wrap_mode_active())
        return view->Fl_Text_Editor::handle(FL_KEYBOARD) != 0;
    return false;
}
