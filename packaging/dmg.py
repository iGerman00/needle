"""Builds the macOS disk image, with its backdrop and icon places, on any system.

    python3 packaging/dmg.py Needle.app Needle-macos.dmg
    python3 packaging/dmg.py --draw    # after changing packaging/dmg/background.html

Building needs xorriso and the Python packages ds_store and mac_alias. Drawing needs Chrome and ImageMagick.
"""

import datetime
import os
import pathlib
import shutil
import struct
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent / "dmg"
NAME = "Needle"
WIDTH, HEIGHT, TITLE_BAR = 660, 356, 28
ICON = 128
THEN = datetime.datetime(2026, 1, 1, tzinfo=datetime.timezone.utc)
# Centres of the icons, over the wells in background.html.
PLACES = {"Needle.app": (170, 192), "Applications": (490, 192)}


def draw():
    """One picture for plain screens and one for Retina, in a single file that Finder picks from."""
    with tempfile.TemporaryDirectory() as tmp:
        for scale in (1, 2):
            subprocess.run(
                ["google-chrome-stable", "--headless=new", f"--user-data-dir={tmp}/chrome", "--allow-file-access-from-files", "--hide-scrollbars",
                 f"--force-device-scale-factor={scale}", f"--window-size={WIDTH},{HEIGHT + 40}", f"--screenshot={tmp}/{scale}.png", (HERE / "background.html").as_uri()],
                check=True, stderr=subprocess.DEVNULL)
        frames = [a for s in (1, 2) for a in ("(", f"{tmp}/{s}.png", "-strip", "-alpha", "off", "-set", "units", "PixelsPerInch", "-set", "density", str(72 * s), ")")]
        subprocess.run(["magick", *frames, "-compress", "LZW", str(HERE / "background.tiff")], check=True)


class Volume:
    """Just enough of HFS+ to find a file's number and to set what xorriso leaves out."""

    def __init__(self, data):
        self.data = data
        assert data[1024:1028] == b"H+\0\4", "not an HFS+ volume"
        block, = struct.unpack_from(">I", data, 1024 + 40)
        extents = struct.unpack_from(">8I", data, 1024 + 272 + 16)
        # xorriso writes the catalog in one piece.
        assert extents[2:] == (0,) * 6
        self.catalog = extents[0] * block
        self.records = dict(self.walk())

    def walk(self):
        """Every folder and file as ((parent, name), offset of its record)."""
        d, c = self.data, self.catalog
        node, = struct.unpack_from(">I", d, c + 24)
        size, = struct.unpack_from(">H", d, c + 32)
        while node:
            n = c + node * size
            node, _, kind, _, count = struct.unpack_from(">IIbBH", d, n)
            assert kind == -1
            for i in range(count):
                at = n + struct.unpack_from(">H", d, n + size - 2 * (i + 1))[0]
                length, parent, chars = struct.unpack_from(">HIH", d, at)
                name = d[at + 8:at + 8 + 2 * chars].decode("utf-16-be")
                body = at + 2 + length
                if struct.unpack_from(">H", d, body)[0] in (1, 2):
                    yield (parent, name), body

    def number(self, *path):
        at = 2
        for name in path:
            at, = struct.unpack_from(">I", self.data, self.records[at, name] + 8)
        return at

    def recount(self):
        """Note which blocks are in use. xorriso's own list is off by one, which a Mac's disk check calls corrupt."""
        d = self.data
        size, total = struct.unpack_from(">2I", d, 1024 + 40)
        used = {0, (len(d) - 1024) // size, total - 1}
        forks = [1024 + at for at in (112, 192, 272, 352, 432)]
        forks += [at + fork for at in self.records.values() if d[at + 1] == 2 for fork in (88, 168)]
        for fork in forks:
            for i in range(8):
                start, count = struct.unpack_from(">2I", d, fork + 16 + 8 * i)
                used.update(range(start, start + count))
        bitmap = struct.unpack_from(">I", d, 1024 + 112 + 16)[0] * size
        length, = struct.unpack_from(">Q", d, 1024 + 112)
        d[bitmap:bitmap + length] = bytes(length)
        for b in used:
            d[bitmap + b // 8] |= 0x80 >> b % 8
        for header in (1024, len(d) - 1024):
            struct.pack_into(">I", d, header + 48, total - len(used))

    def finish(self):
        """Date the volume as the picture reference expects, open its window when mounted, and give the disk its own icon."""
        for header in (1024, len(self.data) - 1024):
            struct.pack_into(">I", self.data, header + 16, mac_time(THEN))
            struct.pack_into(">I", self.data, header + 80 + 8, 2)  # the top folder
        self.recount()
        flags = self.records[1, NAME] + 48 + 8
        struct.pack_into(">H", self.data, flags, struct.unpack_from(">H", self.data, flags)[0] | 0x0400)


def mac_time(t):
    return int((t - datetime.datetime(1904, 1, 1, tzinfo=datetime.timezone.utc)).total_seconds())


def picture_reference(volume):
    from mac_alias import Alias
    from mac_alias.alias import ALIAS_EJECTABLE_DISK, ALIAS_KIND_FILE, TargetInfo, VolumeInfo

    folder, file = volume.number(".background"), volume.number(".background", "background.tiff")
    disk = VolumeInfo(NAME, THEN, b"H+", ALIAS_EJECTABLE_DISK, 0, b"\0\0", posix_path=f"/Volumes/{NAME}")
    target = TargetInfo(ALIAS_KIND_FILE, "background.tiff", folder, file, THEN, b"\0\0\0\0", b"\0\0\0\0", folder_name=".background", cnid_path=[folder],
                        carbon_path=f"{NAME}:.background:\0background.tiff", posix_path="/.background/background.tiff")
    return Alias(volume=disk, target=target).to_bytes()


def lay_out(path, picture):
    from ds_store import DSStore

    with DSStore.open(str(path), "w+") as d:
        d["."]["vSrn"] = ("long", 1)
        d["."]["icvl"] = (b"type", b"icnv")
        d["."]["bwsp"] = {
            "WindowBounds": f"{{{{240, 240}}, {{{WIDTH}, {HEIGHT + TITLE_BAR}}}}}",
            "ContainerShowSidebar": False, "ShowSidebar": False, "SidebarWidth": 0, "ShowToolbar": False,
            "ShowTabView": False, "ShowStatusBar": False, "ShowPathbar": False, "PreviewPaneVisibility": False,
        }
        d["."]["icvp"] = {
            "viewOptionsVersion": 1, "backgroundType": 2, "backgroundImageAlias": picture,
            "backgroundColorRed": 1.0, "backgroundColorGreen": 1.0, "backgroundColorBlue": 1.0,
            "iconSize": float(ICON), "textSize": 13.0, "labelOnBottom": True, "arrangeBy": "none", "gridSpacing": 100.0,
            "gridOffsetX": 0.0, "gridOffsetY": 0.0, "showIconPreview": True, "showItemInfo": False,
        }
        for name, place in PLACES.items():
            d[name]["Iloc"] = place
        # Out of the way for people whose Finder shows hidden files.
        for i, name in enumerate((".background", ".DS_Store", ".VolumeIcon.icns")):
            d[name]["Iloc"] = (170 + 160 * i, HEIGHT + 300)


def make_volume(root, tmp):
    """xorriso makes a CD image with a Mac volume inside. Only that volume can open its own window, so keep just that."""
    image = pathlib.Path(tmp) / "hybrid.iso"
    image.unlink(missing_ok=True)
    subprocess.run(["xorriso", "-as", "mkisofs", "-quiet", "-D", "-l", "-V", NAME, "-R", "-hfsplus", "-apm-block-size", "2048",
                    "-uid", "0", "-gid", "0", "-o", str(image), str(root)], check=True, stderr=subprocess.DEVNULL)
    data = image.read_bytes()
    for entry in range(2048, 2048 * 16, 2048):
        if data[entry:entry + 2] == b"PM" and data[entry + 48:entry + 57] == b"Apple_HFS":
            start, blocks = struct.unpack_from(">II", data, entry + 8)
            return Volume(bytearray(data[start * 2048:(start + blocks) * 2048]))
    sys.exit("xorriso made no Mac volume")


def build(app, out):
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp) / "root"
        shutil.copytree(app, root / f"{NAME}.app", symlinks=True)
        (root / "Applications").symlink_to("/Applications")
        (root / ".background").mkdir()
        shutil.copyfile(HERE / "background.tiff", root / ".background/background.tiff")
        os.utime(root / ".background/background.tiff", (THEN.timestamp(),) * 2)
        shutil.copyfile(next(root.glob("*.app/Contents/Resources/*.icns")), root / ".VolumeIcon.icns")
        root.chmod(0o755)
        # The layout names the picture by its number on the volume, so make one to learn it.
        lay_out(root / ".DS_Store", b"")
        picture = picture_reference(make_volume(root, tmp))
        (root / ".DS_Store").unlink()
        lay_out(root / ".DS_Store", picture)
        volume = make_volume(root, tmp)
        assert picture_reference(volume) == picture
        volume.finish()
        pathlib.Path(out).write_bytes(volume.data)


if sys.argv[1:] == ["--draw"]:
    draw()
elif len(sys.argv) == 3:
    build(*sys.argv[1:])
else:
    sys.exit(__doc__)
