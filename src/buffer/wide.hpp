// FLTK measures each prefix of an unbroken run during a hit test. A run
// that begins thousands of points offscreen can also disappear entirely
// on some graphics backends. Rebase only this call on the visible bytes.
// The editor, native selection and style buffer all retain absolute offsets.
struct Wide : Fl_Text_Display {
    static constexpr int threshold = 4096;

    struct Run {
        int start, count, delta, right;
        int tail = 0, tail_delta = 0;
    };

    static bool active(Fl_Text_Display& view) {
        return Fl::abi_check() && view.buffer() && !(view.*&Wide::mContinuousWrap) &&
            view.*&Wide::mHorizOffset >= threshold && view.*&Wide::mLineStarts &&
            view.*&Wide::mMaxsize > 0 && view.*&Wide::mNVisibleLines > 0;
    }

    // Only the supported fixed-pitch editor font can skip shaping plain
    // printable runs. The editor mirrors its 24 styles for review marks.
    // Compare has a 32-entry set with extra one-sided syntax colors.
    // The last entry in each set controls line height only.
    static int cell_width(Fl_Text_Display& view) {
        const int n = view.*&Wide::mNStyles;
        const auto *styles = view.*&Wide::mStyleTable;
        if (n && !styles) return 0;
        const double width = view.col_to_x(1);
        if (width < 1 || width > 1024 || width != int(width)) return 0;
        for (int i = 0; i < n; ++i) {
            if (((n == 24 || n == 48) && i % 24 == 23) || (n == 32 && i == 31)) continue;
            if (styles[i].font != view.textfont() || styles[i].size != view.textsize())
                return 0;
        }
        for (char c = 32; c < 127; ++c)
            if ((view.*&Wide::string_width)(&c, 1, 0) != width) return 0;
        return int(width);
    }

    // Read around the edit gap without copying the document or looking
    // through the gap. Coordinates are absolute byte offsets.
    static bool printable(Fl_Text_Buffer *buf, int start, int n) {
        while (n > 0) {
            int count = n;
            const char *bytes = buf->address(start);
            while (bytes + count - 1 != buf->address(start + count - 1))
                count /= 2;
            unsigned special = 0;
            for (int j = 0; j < count; ++j)
                special |= unsigned(static_cast<unsigned char>(bytes[j]) - 32) > 94;
            if (special) return false;
            start += count;
            n -= count;
        }
        return true;
    }

    // A tab is already a shaping boundary in FLTK. For a verified mono
    // font, count printable cells and measure whole Unicode fields with the
    // native shaper. Reuse only an identical adjacent field during this call.
    // No content or pointer survives a buffer edit.
    static int measure(Fl_Text_Display& view, int from, int length, int cell) {
        auto native = [&] {
            return (view.*&Wide::handle_vline)(GET_WIDTH, from, length, 0, 0, 0, 0, 0, 0);
        };
        if (!length) return 0;
        if (length > 8 * 1024 * 1024) return native();
        auto *buf = view.buffer();
        if (!cell) {
#ifndef AIREDIT_VIEWPORT
            return native();
#else
            // Do not bypass shaping boundaries in a styled or selected
            // proportional run. FLTK may kern it differently at a break.
            auto touches = [&](const Fl_Text_Selection *s) {
                return s->selected() && s->start() < from + length && s->end() > from;
            };
            if ((view.style_buffer() && view.style_buffer()->length()) ||
                touches(buf->primary_selection()) || touches(buf->secondary_selection()) ||
                touches(buf->highlight_selection())) return native();
#endif
        }
        const double step = view.col_to_x(buf->tab_distance());
        if (step < 1 || step > INT_MAX) return native();
        std::unique_ptr<char, decltype(&std::free)> copy(nullptr, &std::free);
        const char *bytes = buf->address(from);
        if (bytes + length - 1 != buf->address(from + length - 1)) {
            copy.reset(buf->text_range(from, from + length));
            bytes = copy.get();
            if (!bytes) return native();
        }
        const char *prev = nullptr;
        int prev_len = 0;
        double previous_width = 0;
        double width = 0;
        for (int first = 0; first < length;) {
            const char *start = bytes + first;
            auto *tab = static_cast<const char *>(std::memchr(start, '\t', length - first));
            int count = tab ? int(tab - start) : length - first;
            unsigned special = 0;
            for (int i = 0; i < count; ++i)
                special |= unsigned(static_cast<unsigned char>(start[i]) - 32) > 94;
            if (!count || (cell && !special)) {
                width += double(cell) * count;
            } else {
                // A style transition inside a Unicode field can split
                // shaping. Keep the native answer in that case.
                auto *styles = view.style_buffer();
                int pos = from + first;
                if (styles && pos < styles->length() && count > 1) {
                    if (count > styles->length() - pos) return native();
                    const char *style = styles->address(pos);
                    if (style + count - 1 != styles->address(pos + count - 1) ||
                        std::memcmp(style, style + 1, count - 1)) return native();
                }
                if (prev_len != count || std::memcmp(start, prev, count)) {
                    prev = start;
                    prev_len = count;
                    previous_width = (view.*&Wide::string_width)(start, count, 0);
                }
                width += previous_width;
            }
            if (tab) width = (std::floor(width / step) + 1) * step;
            if (width > INT_MAX) return native();
            first += count + 1;
        }
        return int(width);
    }

    static bool locate(Fl_Text_Display& view, int from, int length, Run& run,
                       int cell = 0, int extent = 0) {
        if (from < 0 || length < 512 || length > view.buffer()->length() - from)
            return false;
        const int end = from + length;
        const int scroll = view.*&Wide::mHorizOffset;
        const auto& area = view.*&Wide::text_area;
        // One probe for ordinary monospaced text. If the row has tabs or
        // mixed scripts, converge on a UTF-8 boundary just before the viewport.
        int measured = 0, points = 0;
        auto width = [&](int n) {
            // Reuse an exact prefix inside this probe only. An intervening
            // tab or Unicode field always needs its own native measurement.
            const int lo = std::min(n, measured), hi = std::max(n, measured);
            if (cell && lo > 0 && hi - lo < 8192 &&
                printable(view.buffer(), from + lo, hi - lo) &&
                points <= INT_MAX - (hi - lo) * cell)
                points += (n - measured) * cell;
            else
                points = measure(view, from, n, cell);
            measured = n;
            return points;
        };
        const double pitch = std::max(1., view.col_to_x(1));
        // Leave room for small pans in either direction when the next
        // frame can reuse a measured anchor.
        const int margin = cell ? 1024 : 640;
        int low = from, high = end;
        // Start proportional fonts at the same fraction of the measured
        // row. Always verify the proposed position with native glyph metrics.
        const double guess = !cell && extent > 0
            ? double(scroll - margin) * length / extent : (scroll - margin) / pitch;
        int pos = from + int(std::min(double(length), guess));
        int delta;
        for (int probe = 0; ; ++probe) {
            pos = view.buffer()->utf8_align(pos);
            delta = scroll - width(pos - from);
            if (delta >= 0 && (delta <= 2 * margin || pos == end)) break;
            if (delta < 0) high = pos;
            else low = pos;
            if (high <= low || view.buffer()->next_char(low) >= high) return false;
            // Correct a fixed offset from a multilingual prefix once.
            // Always fall back to bisection if the estimate is inaccurate.
            const double estimate = !cell && points > 0
                ? from + double(scroll - margin) * measured / points
                : pos + (delta - double(margin)) / pitch;
            pos = probe == 0 && estimate > low && estimate < high
                ? int(estimate) : low + (high - low) / 2;
            if (view.buffer()->utf8_align(pos) <= low) pos = view.buffer()->next_char(low);
        }
        if (pos == end) {
            // The entire record is left of the viewport. Its end is
            // still the correct click target on the empty part of the row.
            run = {end, 0, delta, area.x + area.w};
            return true;
        }
        if (pos == from) return false;
        const int size = std::min(end - pos, std::max(4096, 4 * area.w));
        int stop = view.buffer()->utf8_align(pos + size);
        int right = area.x + area.w;
        // A tab already splits the native run. Keep it and subsequent
        // text at the original tab stops, including partial selections.
        for (int i = pos; i < stop; ++i) {
            if (view.buffer()->byte_at(i) != '\t') continue;
            const int at_tab = width(i - from);
            right = area.x + (at_tab - scroll);
            run = {pos, i - pos, delta, right, stop - i, 0};
            // Start the second piece on the preceding tab stop and clip
            // it at the measured start of the tab. Never round a tab stop
            // twice on platforms with fractional cell widths.
            const double step = pitch * view.buffer()->tab_distance();
            if (step < 1 || step > INT_MAX) run.tail = -1;
            else if (int(step) == step)
                run.tail_delta = scroll - (at_tab - at_tab % int(step));
            else {
                // With a fractional pitch use the absolute position just
                // after this tab. Rebasing multiple fractional stops on
                // the same integer origin can accumulate a pixel of drift.
                for (int j = i + 1; j < stop; ++j)
                    if (view.buffer()->byte_at(j) == '\t') {
                        run.tail = -1;
                        return true;
                    }
                const int next = width(i + 1 - from);
                if (next - int(step) > at_tab) run.tail = -1;
                else run.tail_delta = scroll - (next - int(step));
            }
            return true;
        }
        run = {pos, stop - pos, delta, right};
        return run.count > 0;
    }

    static int apply(Fl_Text_Display& view, const Run& run, int mode, int top, int x) {
        const auto& area = view.*&Wide::text_area;
        const int scroll = view.*&Wide::mHorizOffset;
        view.*&Wide::mHorizOffset = run.delta;
        const int result = (view.*&Wide::handle_vline)(mode, run.start, run.count,
            0, INT_MAX, top, top + (view.*&Wide::mMaxsize), area.x, x);
        view.*&Wide::mHorizOffset = scroll;
        return result;
    }

    static void draw_parts(Fl_Text_Display& view, const Run& run, int top) {
        const auto& area = view.*&Wide::text_area;
        const int height = view.*&Wide::mMaxsize;
        const int right = area.x + area.w;
        if (!run.count && !run.tail) {
            fl_rectf(area.x, top, area.w, height, view.color());
            return;
        }
        const int split = run.tail ? std::min(right, run.right) : right;
        if (split > area.x && run.count) {
            fl_push_clip(area.x, top, split - area.x, height);
            apply(view, run, DRAW_LINE, top, split);
            fl_pop_clip();
        }
        if (split < right && run.tail > 0) {
            const Run tail{run.start + run.count, run.tail, run.tail_delta, right};
            const int begin = std::max(split, area.x);
            fl_push_clip(begin, top, right - begin, height);
            apply(view, tail, DRAW_LINE, top, right);
            fl_pop_clip();
        }
    }

    static bool draw_run(Fl_Text_Display& view, int from, int length, int top) {
        const auto& area = view.*&Wide::text_area;
        const int height = view.*&Wide::mMaxsize;
        Run run;
        if (!fl_not_clipped(area.x, top, area.w, height) ||
            !locate(view, from, length, run)) return false;
        draw_parts(view, run, top);
        return true;
    }

    static int hit(Fl_Text_Display& view, int x, int y, bool cursor) {
        if (!active(view)) return -1;
        const auto& area = view.*&Wide::text_area;
        // Queries just beyond an edge (gutter clicks or clipped ranges)
        // should resolve to that edge, without measuring a hidden prefix.
        if (area.w < 1 || area.h < 1) return -1;
        x = std::max(area.x, std::min(x, area.x + area.w));
        y = std::max(area.y, std::min(y, area.y + area.h - 1));
        const int index = std::min((y - area.y) / (view.*&Wide::mMaxsize),
                                   (view.*&Wide::mNVisibleLines) - 1);
        const int from = (view.*&Wide::mLineStarts)[index];
        Run run;
        int pitch = 0;
#ifdef AIREDIT_VIEWPORT
        pitch = cell_width(view);
#endif
        if (!locate(view, from, (view.*&Wide::vline_length)(index), run, pitch)) return -1;
        if (!run.count && !run.tail) return run.start;
        if (run.tail && x >= run.right) {
            if (run.tail < 0) return -1;
            const int tab = run.start + run.count;
            const int next = area.x - run.tail_delta +
                int(view.col_to_x(view.buffer()->tab_distance()));
            if (x < next)
                return tab + int(cursor && (x - run.right) > (next - x));
            if (run.tail == 1) return tab + 1;
            const double step = view.col_to_x(view.buffer()->tab_distance());
            if (int(step) == step)
                run = {tab, run.tail, run.tail_delta, area.x + area.w};
            else
                run = {tab + 1, run.tail - 1, area.x - next, area.x + area.w};
        }
        return apply(view, run, cursor ? FIND_CURSOR_INDEX : FIND_INDEX, y, x);
    }

    // Supply the resolved byte directly. Keep native word/line selection,
    // drag anchors and release handling. Leave scrollbars and DnD to FLTK.
    static bool pointer(Fl_Text_Editor& view, int pos, bool drag) {
        if (pos < 0 || !view.buffer() || pos > view.buffer()->length()) return false;
        const auto& area = view.*&Wide::text_area;
        if (Fl::event_x() >= area.x + area.w || Fl::event_y() >= area.y + area.h ||
            (drag && (Fl::event_x() < area.x || Fl::event_y() < area.y))) return false;
        int& kind = view.*&Wide::dragType;
        int& anchor = view.*&Wide::dragPos;
        if (drag) {
            if (kind < DRAG_CHAR) return false;
            fl_text_drag_me(pos, &view);
            return true;
        }
        if (Fl::focus() != &view) view.take_focus();
        if (!view.buffer() || pos > view.buffer()->length()) return true;
        view.*&Wide::dragging = 1;
        if (Fl::event_state(FL_SHIFT)) {
            kind = DRAG_CHAR;
            if (view.buffer()->selected()) fl_text_drag_prepare(pos, -1, &view);
            else anchor = view.insert_position();
            fl_text_drag_me(pos, &view);
            return true;
        }
        anchor = pos;
        if (view.buffer()->primary_selection()->includes(pos)) {
            kind = DRAG_START_DND;
            return true;
        }
        kind = Fl::event_clicks();
        if (kind == DRAG_WORD) {
            anchor = view.word_start(pos);
            view.buffer()->select(anchor, view.word_end(pos));
        } else {
            view.buffer()->unselect();
        }
        view.insert_position(view.buffer()->selected() ?
            view.buffer()->primary_selection()->end() : pos);
        view.show_insert_position();
        return true;
    }
};
