#include <CoreText/CoreText.h>

// These surfaces never share a drawing context with the UI thread.
static CTFontRef font_named(const char *name, int size) {
    CFStringRef family = CFStringCreateWithCString(nullptr, name, kCFStringEncodingUTF8);
    if (!family) return nullptr;
    CTFontRef font = CTFontCreateWithName(family, size, nullptr);
    CFRelease(family);
    return font;
}

static CGContextRef bitmap(size_t width, size_t height) {
    CGColorSpaceRef color = CGColorSpaceCreateDeviceRGB();
    if (!color) return nullptr;
    CGContextRef target = CGBitmapContextCreate(nullptr, width, height, 8, 0, color,
        kCGImageAlphaPremultipliedFirst);
    CGColorSpaceRelease(color);
    return target;
}

extern "C" void airedit_prepare_face(const char *name) {
    CTFontRef font = font_named(name, 12);
    if (!font) return;
    UniChar digit = '1';
    CGGlyph glyph;
    if (CTFontGetGlyphsForCharacters(font, &digit, &glyph, 1)) {
        if (CGContextRef target = bitmap(32, 32)) {
            const CGPoint position = { 0, 8 };
            CTFontDrawGlyphs(font, &glyph, &position, 1, target);
            CGContextRelease(target);
        }
    }
    CFRelease(font);
}

// A single shaped run triggers fallback lookup for the active scripts.
// The caller supplies fixed glyphs only, never the contents of a draft.
extern "C" void airedit_prepare_scripts(const char *name, int size, const UInt8 *sample, CFIndex len) {
    CTFontRef font = font_named(name, size);
    if (!font) return;
    CFStringRef probes = CFStringCreateWithBytes(nullptr, sample, len, kCFStringEncodingUTF8, false);
    if (probes) {
        CFMutableAttributedStringRef run = CFAttributedStringCreateMutable(nullptr, 0);
        if (run) {
            CFAttributedStringReplaceString(run, CFRangeMake(0, 0), probes);
            CFAttributedStringSetAttribute(run, CFRangeMake(0, CFStringGetLength(probes)),
                                           kCTFontAttributeName, font);
            CTLineRef line = CTLineCreateWithAttributedString(run);
            if (line) {
                if (CGContextRef target = bitmap(512, 80)) {
                    CGContextScaleCTM(target, 2, 2);
                    CGContextSetTextPosition(target, 0, 10);
                    CTLineDraw(line, target);
                    CGContextRelease(target);
                }
                CFRelease(line);
            }
            CFRelease(run);
        }
        CFRelease(probes);
    }
    CFRelease(font);
}
