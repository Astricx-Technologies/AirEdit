// Draw one unstyled ASCII run per row using the same Core Text face,
// baseline and color space as FLTK's Quartz driver. The tables below hold
// the font's printable alphabet only. Never retain document glyphs or rows.
struct PlainFont {
    CTFontRef font = nullptr;
    CGColorSpaceRef space = nullptr;
    CGContextRef gc = nullptr;  // borrowed for the current paint
    CGAffineTransform saved_text;
    CGGlyph glyphs[95];
    int step = 0;

    PlainFont() = default;
    PlainFont(const PlainFont&) = delete;
    PlainFont& operator=(const PlainFont&) = delete;

    ~PlainFont() {
        if (space) CGColorSpaceRelease(space);
        if (font) CFRelease(font);
    }

    bool prepare(Fl_Font face, int size) {
        // Only the bundled face without ligatures is eligible. System
        // fonts, substituted faces, printing and IME text stay with FLTK.
        const char *name = Fl::get_font(face);
        if (!name || std::strcmp(name, "JetBrains Mono NL Regular") ||
            size < 10 || size > 30 ||
            Fl_Surface_Device::surface() != Fl_Display_Device::display_device()) return false;
        gc = static_cast<CGContextRef>(Fl_Surface_Device::surface()->driver()->gc());
        if (!gc) return false;

        const auto family = CFSTR("JetBrains Mono NL Regular");
        CTFontRef nominal = CTFontCreateWithName(family, size, nullptr);
        if (!nominal) return false;
        const UniChar probe = 'W';
        CGGlyph wide;
        const double width = CTFontGetGlyphsForCharacters(nominal, &probe, &wide, 1) ?
            CTFontGetAdvancesForGlyphs(nominal, kCTFontOrientationHorizontal, &wide, nullptr, 1) : 0;
        CFRelease(nominal);
        if (!(width >= 1 && width <= size)) return false;
        // Quartz rounds the advance of a fixed-pitch face to integral points.
        step = int(width + .5);
        font = CTFontCreateWithName(family, size / (width / step), nullptr);
        if (!font) return false;
        CFStringRef actual = CTFontCopyPostScriptName(font);
        if (!actual) return false;
        const bool exact = CFEqual(actual, CFSTR("JetBrainsMonoNL-Regular"));
        CFRelease(actual);
        if (!exact) return false;
        UniChar letters[95];
        for (int i = 0; i < 95; ++i) letters[i] = 32 + i;
        if (!CTFontGetGlyphsForCharacters(font, letters, glyphs, 95)) return false;
        CGSize advances[95];
        CTFontGetAdvancesForGlyphs(font, kCTFontOrientationHorizontal, glyphs, advances, 95);
        // A scaled 11 pt face, for example, can differ from the grid by
        // floating-point roundoff. Even 512 cells must stay subpixel-close.
        for (const auto& delta : advances)
            if (!(std::abs(delta.width - step) < 1e-6)) return false;
        space = CGColorSpaceCreateWithName(kCGColorSpaceGenericRGB);
        return space != nullptr;
    }

    void begin(Fl_Color color) {
        saved_text = CGContextGetTextMatrix(gc);
        CGContextSaveGState(gc);
        CGContextScaleCTM(gc, 1, -1);
        CGContextSetTextMatrix(gc, CGAffineTransformIdentity);
        CGContextSetShouldAntialias(gc, true);
        uchar r, g, b;
        Fl::get_color(color, r, g, b);
        const CGFloat rgba[] = {r/255.0f, g/255.0f, b/255.0f, 1};
        CGContextSetFillColorSpace(gc, space);
        CGContextSetFillColor(gc, rgba);
    }

    static constexpr int max_bytes = 512;
    void draw(const char *text, int len, int x, int baseline) const {
        if (!text || len <= 0 || len > max_bytes) return;
        CGGlyph row[max_bytes];
        CGPoint pos[max_bytes];
        int count = 0;
        for (int i = 0; i < len; ++i) {
            const auto byte = static_cast<unsigned char>(text[i]);
            if (byte == ' ') continue;
            if (byte < 32 || byte > 126) return;
            row[count] = glyphs[byte - 32];
            // FLTK's integer draw offsets the baseline by half a point.
            pos[count++] = CGPointMake(x + i * step, -baseline - .5);
        }
        if (count) CTFontDrawGlyphs(font, row, pos, count, gc);
    }

    void end() {
        CGContextRestoreGState(gc);
        CGContextSetTextMatrix(gc, saved_text);
    }
};
