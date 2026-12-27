// No shared printer settings, AppKit windows or FLTK drawing on the PDF worker.
#include <CoreText/CoreText.h>
#include <cmath>
#include <cstdio>
#include <cstring>

extern "C" CTFontRef airedit_pdf_font(const char *name, int size) {
    CFStringRef family = CFStringCreateWithCString(nullptr, name, kCFStringEncodingUTF8);
    if (!family) return nullptr;
    CTFontRef font = CTFontCreateWithName(family, size, nullptr);
    CFRelease(family);
    return font;
}

extern "C" void airedit_pdf_release(CTFontRef font) {
    CFRelease(font);
}

// Both pagination and rendering shape the complete candidate run. This
// lets Core Text select fallback faces and position RTL and combining marks.
static double line(CTFontRef font, const char *utf8, size_t length,
                   CGContextRef pdf, double y, bool center = false) {
    if (length == 0) return 0;
    CFStringRef text = CFStringCreateWithBytes(nullptr, (const UInt8 *)utf8, length,
                                              kCFStringEncodingUTF8, false);
    if (!text) return INFINITY;
    const void *key = kCTFontAttributeName, *value = font;
    CFDictionaryRef style = CFDictionaryCreate(nullptr, &key, &value, 1,
        &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    CFAttributedStringRef attributed = CFAttributedStringCreate(nullptr, text, style);
    CFRelease(style);
    CTLineRef shaped = CTLineCreateWithAttributedString(attributed);
    CFRelease(attributed);
    double width = shaped ? CTLineGetTypographicBounds(shaped, nullptr, nullptr, nullptr) : INFINITY;
    if (pdf && shaped) {
        CGContextSetTextPosition(pdf, center ? (595 - width) / 2 : 33.5, y);
        if (__builtin_available(macOS 10.15, *)) {
            const void *property = kCGPDFTagPropertyActualText, *original = text;
            CFDictionaryRef tags = CFDictionaryCreate(nullptr, &property, &original, 1,
                &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
            CGPDFContextBeginTag(pdf, CGPDFTagTypeParagraph, tags);
            CFRelease(tags);
        }
        CTLineDraw(shaped, pdf);
        if (__builtin_available(macOS 10.15, *)) CGPDFContextEndTag(pdf);
    }
    if (shaped) CFRelease(shaped);
    CFRelease(text);
    return width;
}

extern "C" double airedit_pdf_width(CTFontRef font, const char *text, size_t length) {
    return line(font, text, length, nullptr, 0);
}

extern "C" bool airedit_pdf_draw(CTFontRef font, const char *path, const char *const *rows,
                                 int count, int perPage) {
    CFURLRef url = CFURLCreateFromFileSystemRepresentation(nullptr, (const UInt8 *)path,
                                                          strlen(path), false);
    if (!url) return false;
    const CGRect page = CGRectMake(0, 0, 595, 842);
    CGContextRef pdf = CGPDFContextCreateWithURL(url, &page, nullptr);
    CFRelease(url);
    if (!pdf) return false;
    CTFontRef footer = CTFontCreateWithName(CFSTR("Helvetica"), 9, nullptr);
    bool ok = footer != nullptr;
    const int pages = (count + perPage - 1) / perPage;
    for (int p = 0; ok && p < pages; ++p) {
        CGPDFContextBeginPage(pdf, nullptr);
        CGContextSetTextMatrix(pdf, CGAffineTransformIdentity);
        for (int i = 0; i < perPage && p * perPage + i < count; ++i) {
            const char *row = rows[p * perPage + i];
            if (!std::isfinite(line(font, row, strlen(row), pdf, 807 - 13 * i))) {
                ok = false;
                break;
            }
        }
        char label[64];
        snprintf(label, sizeof label, "Page %d of %d", p + 1, pages);
        if (!std::isfinite(line(footer, label, strlen(label), pdf, 18, true))) ok = false;
        CGPDFContextEndPage(pdf);
    }
    if (footer) CFRelease(footer);
    CGPDFContextClose(pdf);
    CGContextRelease(pdf);
    return ok;
}
