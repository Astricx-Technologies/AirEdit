// The renderer only receives an isolated temporary path, never a user destination.
#include <FL/Fl_PDF_File_Surface.H>

extern "C" int airedit_render_pdf(const char *path, int count, const void *context,
                          float (*scale)(int, int), int (*draw)(const void *, int)) {
    Fl_PDF_File_Surface pdf;
    if (pdf.begin_document(path)) return 1;
    int w = 0, h = 0;
    int result = pdf.printable_rect(&w, &h);
    const float factor = scale(w, h);
    if (factor <= 0) result = 2;
    for (int page = 1; !result && page <= count; ++page) {
        if (pdf.begin_page()) {
            result = 3;
            break;
        }
        pdf.scale(factor, factor);
        result = draw(context, page);
        if (pdf.end_page()) result = 4;
    }
    pdf.end_job();
    return result;
}
