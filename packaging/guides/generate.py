"""Generate the checked-in, one-page installation guides and Finder artwork.

Run from any directory with ReportLab, Pillow and Poppler's pdftoppm. None of these
tools ship with the editor. Use only the public AirEdit application icon.
"""
from pathlib import Path
from subprocess import run
from tempfile import TemporaryDirectory

from PIL import Image
from reportlab.lib.colors import HexColor
from reportlab.pdfgen.canvas import Canvas

HERE = Path(__file__).resolve().parent
ICON = str(HERE.parents[1] / "assets/app-icon/airedit-256.png")
RELEASES = "https://github.com/Astricx-Technologies/AirEdit/releases"
INK, TEXT, ACCENT = "#141F39", "#475772", "#4239BE"

# All positions are measured from the top left in points.
class Page:
    def __init__(self, path, title, width, height):
        self.h = height
        self.c = Canvas(str(path), pagesize=(width, height), invariant=True, pageCompression=1)
        self.c.setTitle(title)
        self.c.setAuthor("Astricx Technologies")
        self.c.setCreator("AirEdit")
        self.c.setLineWidth(0.75)

    def box(self, x, y, w, h, r, fill, line=None):
        self.c.setFillColor(HexColor(fill))
        if line:
            self.c.setStrokeColor(HexColor(line))
        self.c.roundRect(x, self.h-y-h, w, h, r, stroke=int(bool(line)), fill=1)

    def text(self, x, y, s, size=15, bold=False, color=INK, *, center=False, limit=None):
        font = "Helvetica-Bold" if bold else "Helvetica"
        extent = self.c.stringWidth(s, font, size)
        if limit and extent > limit:
            raise ValueError(f"{extent:.1f} > {limit} pt for {s}")
        self.c.setFont(font, size)
        self.c.setFillColor(HexColor(color))
        self.c.drawString(x - (extent/2 if center else 0), self.h-y, s)
        return extent

    def link(self, x, y, label, url):
        w = self.text(x, y, label, 12.5, True, ACCENT)
        self.c.linkURL(url, (x, self.h-y-3, x+w, self.h-y+13), relative=0, thickness=0)

    def icon(self, x, y, size):
        self.c.drawImage(ICON, x, self.h-y-size, size, size, mask="auto")

    def shield(self, x, y, color):
        self.c.saveState()
        self.c.translate(x, self.h-y)
        self.c.setStrokeColor(HexColor(color))
        self.c.setLineWidth(1.8)
        self.c.setLineJoin(1)
        self.c.setLineCap(1)
        p = self.c.beginPath()
        p.moveTo(11, 0)
        p.lineTo(20, -3)
        p.curveTo(20, -13, 19, -16, 11, -20)
        p.curveTo(3, -16, 2, -13, 2, -3)
        p.close()
        p.moveTo(7, -10)
        p.lineTo(10, -13)
        p.lineTo(15, -7)
        self.c.drawPath(p)
        self.c.restoreState()

def mac_panel(p):
    p.box(47, 169, 406, 177, 12, "#F7F7FA", "#BDC5DB")
    for i, color in enumerate(("#FF6058", "#FFBD44", "#29C941")):
        p.box(62+i*15, 184, 10, 10, 5, color)
    p.text(250, 195, "Privacy & Security", 15, True, center=True)
    p.text(67, 226, "Security", 14, True)
    p.box(65, 236, 370, 96, 9, "#FFFFFF", "#DEDFE4")
    p.icon(74, 247, 41)
    p.text(122, 264, "AirEdit was blocked because Apple", 14, True)
    p.text(122, 282, "could not verify the developer.", 14)
    p.c.setLineWidth(2)
    p.box(283, 293, 136, 29, 7, "#FFFFFF", "#2680EC")
    p.text(351, 312, "Open Anyway", 14, True, "#1454A9", center=True)

def windows_panel(p):
    p.box(47, 169, 406, 177, 7, "#0666B5")
    p.text(66, 205, "Windows protected your PC", 23, color="#FFFFFF")
    p.text(66, 231, "Microsoft Defender SmartScreen", 14, color="#FFFFFF")
    p.text(66, 254, "App       AirEdit-Windows-x64-Setup.exe", 14, color="#FFFFFF")
    p.text(66, 276, "Publisher       Unknown publisher", 14, color="#FFFFFF")
    p.box(176, 295, 121, 34, 2, "#FFFFFF")
    p.text(236, 317, "Run anyway", 14.5, color="#075CA1", center=True)
    p.box(309, 295, 121, 34, 2, "#014E94", "#FFFFFF")
    p.text(369, 317, "Don't run", 14.5, color="#FFFFFF", center=True)

def linux_panel(p):
    p.box(47, 169, 406, 177, 13, "#FAFAFA", "#BFC3D3")
    p.text(250, 197, "Properties", 15, True, center=True)
    p.box(47, 212, 406, 1, 0, "#DFDFE1")
    p.icon(64, 221, 53)
    p.text(131, 243, "AirEdit-Linux-x86_64.AppImage", 15, True)
    p.text(131, 264, "Permissions", 14, color=TEXT)
    p.box(63, 281, 374, 49, 9, "#FFFFFF", "#DDDFE3")
    p.text(78, 311, "Executable as Program", 15)
    p.box(372, 293, 49, 26, 13, "#E95420")
    p.box(396, 296, 20, 20, 10, "#FFFFFF")

def guide(os, title, subtitle, panel, steps, note, help_label, help_url):
    p = Page(HERE / f"AirEdit-{os}-Guide.pdf", title, 500, 756)
    p.c.linearGradient(0, 0, 500, 0, [HexColor("#755BFF"), HexColor("#2B53EF")])
    p.box(0, 5, 500, 751, 0, "#FFFFFF")
    p.icon(23, 17, 52)
    p.text(81, 51, "AirEdit", 22, True)
    p.text(422, 48, os, 15, True, TEXT, center=True)
    p.text(27, 105, title, 29, True, limit=447)
    p.text(28, 134, subtitle, 16, color=TEXT, limit=444)
    p.box(27, 151, 446, 213, 12, "#F0F3FF")
    panel(p)
    for i, (name, line1, line2) in enumerate(steps):
        y = 386 + i*78
        p.box(27, y, 27, 27, 13.5, "#ECEEFF")
        p.text(40.5, y+18, str(i+1), 14, True, ACCENT, center=True)
        p.text(66, y+18, name, 17, True, limit=407)
        p.text(66, y+41, line1, 14.5, color=TEXT, limit=407)
        p.text(66, y+60, line2, 14.5, color=TEXT, limit=407)
    color = "#804018" if os != "Linux" else TEXT
    p.box(27, 627, 446, 64, 10, "#FFF7ED" if os != "Linux" else "#F0F3FF")
    p.shield(41, 649, color)
    for i, line in enumerate(note):
        p.text(76, 654+19*i, line, 14, color=color, limit=386)
    p.link(28, 724, "Release checksums", RELEASES)
    p.link(198, 724, help_label, help_url)
    p.text(390, 724, "Illustration", 12, color=TEXT)
    p.c.save()

def guides():
    guide("macOS", "Open AirEdit on your Mac", "If Apple can’t verify AirEdit", mac_panel, [
        ("Check the download", "Apple hasn’t notarized this build. Proceed only if you trust",
         "the source and the DMG matches the published SHA-256."),
        ("Try opening AirEdit", "Drag AirEdit into Applications. Open it there. If macOS",
         "can’t verify the developer, dismiss the alert."),
        ("Review AirEdit in System Settings", "Open Privacy & Security from the DMG or System Settings.",
         "Scroll to Security and review Open Anyway for AirEdit.")],
        ("Stop if macOS reports malware or damage. Keep",
         "Gatekeeper enabled. Never override a managed block."),
        "Apple Support", "https://support.apple.com/en-us/102445")
    guide("Windows", "Open AirEdit on Windows", "If SmartScreen says the app is unrecognized", windows_panel, [
        ("Check the download", "This build is unsigned. Proceed only if you trust the source",
         "and your EXE or ZIP matches the published SHA-256."),
        ("Choose your package", "Run the installer. For the Portable ZIP, select Extract All,",
         "then open the top-level AirEdit.exe in AirEdit Portable."),
        ("Review the SmartScreen prompt", "For an unrecognized app, select More info. Check the file.",
         "Choose Run anyway only if offered and you trust the file.")],
        ("Stop for a threat warning or an administrator block.",
         "Keep Microsoft Defender SmartScreen enabled."),
        "Microsoft SmartScreen", "https://learn.microsoft.com/windows/security/operating-system-security/system-security/windows-defender-smartscreen/")
    guide("Linux", "Open AirEdit on Linux", "If the AppImage won’t launch", linux_panel, [
        ("Check the download", "Verify the source and published SHA-256. AirEdit needs",
         "an x86-64 desktop with X11 or XWayland."),
        ("Allow this file to run", "Right-click the AppImage and open Properties. Under",
         "Permissions, turn on Executable as Program."),
        ("Launch AirEdit", "Double-click the AppImage. The name of the permission",
         "setting may vary by file manager.")],
        ("Using the DEB instead? Open it in your package installer,",
         "choose Install, then open AirEdit from Applications."),
        "AppImage quick start", "https://docs.appimage.org/introduction/quickstart.html")


def finder_artwork():
    # Finder draws all four icons and their labels at the same size.
    # Leave the lower-right area clear for the shortcut and PDF, even at 2x.
    with TemporaryDirectory() as tmp:
        pdf = Path(tmp) / "installer.pdf"
        p = Page(pdf, "Install AirEdit", 790, 502)
        p.c.linearGradient(0, 0, 790, 0, [HexColor(v) for v in ("#DCEBFF", "#FCFDFF", "#E9E4FF")])
        p.text(395, 55, "Drag AirEdit into Applications", 29, True, center=True)
        p.text(395, 84, "Then open AirEdit from your Applications folder.", 16, color=TEXT, center=True)
        p.c.setStrokeColor(HexColor("#5967E5"))
        p.c.setLineWidth(5)
        p.c.setLineCap(1)
        p.c.setLineJoin(1)
        p.c.lines([(340, 324, 445, 324), (427, 342, 445, 324), (427, 306, 445, 324)])
        p.box(22, 292, 746, 182, 17, "#FFFFFF")
        p.box(455, 313, 1, 138, 0, "#E2E6F1")
        p.shield(45, 316, ACCENT)
        p.text(77, 333, "If macOS can’t verify AirEdit", 18, True)
        p.text(46, 359, "Check the source and SHA-256. This app isn’t notarized.", 14, color=TEXT, limit=398)
        p.text(46, 385, "Dismiss the alert and double-click Privacy & Security.", 14, True, limit=398)
        p.text(46, 407, "Scroll to Security. Choose Open Anyway for AirEdit", 14, color=TEXT, limit=398)
        p.text(46, 425, "only if you trust this copy.", 14, color=TEXT)
        p.text(46, 451, "Stop if macOS reports malware or damage.", 14, color="#804018")
        p.c.save()
        for dpi, suffix in [(72, ""), (144, "@2x")]:
            path = HERE.parent / "macos" / f"install{suffix}"
            run(["pdftoppm", "-r", str(dpi), "-png", "-singlefile", pdf, path], check=True)


def windows_artwork():
    with TemporaryDirectory() as tmp:
        for name, w, h in (("header", 150, 57), ("finish", 164, 314)):
            path = Path(tmp) / name
            p = Page(path.with_suffix(".pdf"), "AirEdit Setup", w, h)
            p.c.linearGradient(0, 0, w, 0, [HexColor("#DEE7FF"), HexColor("#FFFFFF")])
            size = 52 if name == "header" else 120
            p.icon((w-size)/2, (h-size)/2, size)
            p.c.save()
            run(["pdftoppm", "-r", "144", "-singlefile", path.with_suffix(".pdf"), path], check=True)
            with Image.open(path.with_suffix(".ppm")) as bitmap:
                bitmap.save(HERE.parent / "windows" / f"{name}.bmp")


if __name__ == "__main__":
    guides()
    finder_artwork()
    windows_artwork()
