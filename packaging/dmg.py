"""Builds the macOS disk image, with its backdrop and icon places, on any system.

    python3 packaging/dmg.py Needle.app Needle-macos.dmg
    python3 packaging/dmg.py --draw    # after changing packaging/dmg/background.html

Building needs xorriso and the Python packages ds_store and mac_alias. Drawing needs Chrome and ImageMagick.
"""

import datetime
import pathlib
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent / "dmg"
NAME = "Needle"
WIDTH, HEIGHT, TITLE_BAR = 660, 356, 28
ICON = 128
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


def picture_reference():
    """Finder looks the picture up by volume name and path. The rest only has to be well formed."""
    from mac_alias import Alias
    from mac_alias.alias import ALIAS_EJECTABLE_DISK, ALIAS_KIND_FILE, TargetInfo, VolumeInfo

    then = datetime.datetime(2026, 1, 1, tzinfo=datetime.timezone.utc)
    volume = VolumeInfo(NAME, then, b"H+", ALIAS_EJECTABLE_DISK, 0, b"\0\0", posix_path=f"/Volumes/{NAME}")
    target = TargetInfo(ALIAS_KIND_FILE, "background.tiff", 0, 0, then, b"\0\0\0\0", b"\0\0\0\0", folder_name=".background",
                        carbon_path=f"{NAME}:.background:\0background.tiff", posix_path="/.background/background.tiff")
    return Alias(volume=volume, target=target).to_bytes()


def lay_out(path):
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
            "viewOptionsVersion": 1, "backgroundType": 2, "backgroundImageAlias": picture_reference(),
            "backgroundColorRed": 1.0, "backgroundColorGreen": 1.0, "backgroundColorBlue": 1.0,
            "iconSize": float(ICON), "textSize": 13.0, "labelOnBottom": True, "arrangeBy": "none", "gridSpacing": 100.0,
            "gridOffsetX": 0.0, "gridOffsetY": 0.0, "showIconPreview": True, "showItemInfo": False,
        }
        for name, place in PLACES.items():
            d[name]["Iloc"] = place
        # Out of the way for people whose Finder shows hidden files.
        for i, name in enumerate((".background", ".DS_Store")):
            d[name]["Iloc"] = (170 + 320 * i, HEIGHT + 300)


def build(app, out):
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp) / "root"
        shutil.copytree(app, root / f"{NAME}.app", symlinks=True)
        (root / "Applications").symlink_to("/Applications")
        (root / ".background").mkdir()
        shutil.copyfile(HERE / "background.tiff", root / ".background/background.tiff")
        lay_out(root / ".DS_Store")
        root.chmod(0o755)
        pathlib.Path(out).unlink(missing_ok=True)
        subprocess.run(["xorriso", "-as", "mkisofs", "-quiet", "-D", "-l", "-V", NAME, "-no-pad", "-R", "-uid", "0", "-gid", "0", "-o", out, str(root)],
                       check=True, stderr=subprocess.DEVNULL)


if sys.argv[1:] == ["--draw"]:
    draw()
elif len(sys.argv) == 3:
    build(*sys.argv[1:])
else:
    sys.exit(__doc__)
