#!/usr/bin/env python3
"""Generates pictures in many formats and variants, decodes each with the core
and compares the pixels with a reference.

    cargo build --release -p periscope-core
    python3 tools/corpus.py WORKDIR

Needs Pillow, numpy and ImageMagick; cjxl, cjpeg and exiftool add cases.
"""

import ctypes
import os
import shutil
import struct
import subprocess
import sys

import numpy as np
from PIL import Image, ImageCms, ImageDraw, ImageOps, ImageSequence

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LIBRARY = os.path.join(ROOT, "target/release/libperiscope_core.so")


class Core:
    def __init__(self):
        lib = ctypes.CDLL(LIBRARY)
        pointer = ctypes.c_void_p
        lib.ps_loader_new.restype = pointer
        lib.ps_loader_load.restype = pointer
        lib.ps_loader_load.argtypes = [pointer, ctypes.c_char_p, ctypes.POINTER(ctypes.c_int)]
        for name in ("ps_image_width", "ps_image_height"):
            getattr(lib, name).argtypes = [pointer]
        lib.ps_image_frame_count.argtypes = [pointer]
        lib.ps_image_frame_count.restype = ctypes.c_size_t
        lib.ps_image_pixels.argtypes = [pointer, ctypes.c_size_t]
        lib.ps_image_pixels.restype = pointer
        lib.ps_image_free.argtypes = [pointer]
        self.lib = lib
        self.loader = pointer(lib.ps_loader_new(0))

    def load(self, path):
        """Returns (status, list of HxWx4 arrays)."""
        status = ctypes.c_int()
        image = self.lib.ps_loader_load(self.loader, os.fsencode(path), ctypes.byref(status))
        if not image:
            return status.value, []
        width = self.lib.ps_image_width(image)
        height = self.lib.ps_image_height(image)
        frames = []
        for i in range(self.lib.ps_image_frame_count(image)):
            data = ctypes.string_at(self.lib.ps_image_pixels(image, i), width * height * 4)
            frames.append(np.frombuffer(data, np.uint8).reshape(height, width, 4))
        self.lib.ps_image_free(image)
        return 0, frames


def picture(width, height, seed=1):
    """A picture with gradients, sharp edges and some noise: RGBA."""
    y, x = np.mgrid[0:height, 0:width]
    rng = np.random.default_rng(seed)
    r = x * 255 // max(width - 1, 1)
    g = y * 255 // max(height - 1, 1)
    b = ((x // 8 + y // 8) % 2) * 200 + rng.integers(0, 40, x.shape)
    a = np.full(x.shape, 255)
    image = Image.fromarray(np.dstack([r, g, b, a]).astype(np.uint8), "RGBA")
    draw = ImageDraw.Draw(image)
    draw.rectangle([width // 8, height // 8, width // 3, height // 3], fill=(255, 0, 0, 255))
    draw.ellipse([width // 2, height // 2, width - 3, height - 3], fill=(0, 255, 0, 128))
    draw.rectangle([0, height - height // 5, width // 4, height], fill=(0, 0, 255, 0))
    return image


def premultiplied(rgba):
    a = rgba[..., 3:].astype(np.uint32)
    colour = (rgba[..., :3].astype(np.uint32) * a + 127) // 255
    return np.dstack([colour, a]).astype(np.uint8)


def pillow_frames(path):
    with Image.open(path) as image:
        frames = []
        for frame in ImageSequence.Iterator(image):
            f = frame
            if f.mode in ("I;16", "I;16B", "I"):
                f = Image.fromarray((np.asarray(f).astype(np.uint32) >> 8).astype(np.uint8), "L")
            f = ImageOps.exif_transpose(f) if not getattr(image, "is_animated", False) else f
            frames.append(premultiplied(np.asarray(f.convert("RGBA"))))
            if not getattr(image, "is_animated", False) or image.format == "TIFF":
                break
        return frames


def magick_frames(path):
    info = subprocess.run(
        ["convert", path + "[0]", "-auto-orient", "-format", "%w %h", "info:"],
        capture_output=True, check=True, text=True).stdout.split()
    width, height = int(info[0]), int(info[1])
    raw = subprocess.run(
        ["convert", path + "[0]", "-auto-orient", "-colorspace", "sRGB", "-depth", "8", "RGBA:-"],
        capture_output=True, check=True).stdout
    return [premultiplied(np.frombuffer(raw, np.uint8)[: width * height * 4].reshape(height, width, 4))]


class Cases:
    def __init__(self, folder):
        self.folder = folder
        self.cases = []

    def path(self, name):
        return os.path.join(self.folder, name)

    def add(self, name, reference="pillow", tolerance=1.0):
        """`tolerance` is the largest acceptable mean difference per channel."""
        self.cases.append((self.path(name), reference, tolerance))

    def save(self, image, name, reference="pillow", tolerance=1.0, **options):
        try:
            image.save(self.path(name), **options)
        except (OSError, ValueError, KeyError) as e:
            print(f"  (not generated: {name}: {e})")
            return
        self.add(name, reference, tolerance)

    def run(self, command, name, reference="pillow", tolerance=1.0):
        if shutil.which(command[0]) is None:
            return
        done = subprocess.run(command, capture_output=True)
        if done.returncode or not os.path.exists(self.path(name)):
            print(f"  (not generated: {name})")
            return
        self.add(name, reference, tolerance)


def generate(folder):
    c = Cases(folder)
    base = picture(321, 203)
    rgb = base.convert("RGB")
    grey = base.convert("L")
    source = c.path("source.png")
    base.save(source)
    opaque = c.path("source-rgb.png")
    rgb.save(opaque)

    # PNG
    for name, image in {
        "rgba": base, "rgb": rgb, "grey": grey, "grey-alpha": base.convert("LA"),
        "palette": rgb.convert("P"), "one-bit": rgb.convert("1"),
        "grey16": Image.fromarray(np.asarray(grey).astype(np.uint16) * 257),
    }.items():
        c.save(image, f"png-{name}.png")
    c.save(rgb.convert("P"), "png-palette-transparent.png", transparency=5)
    for name, args in {
        "interlaced": ["-interlace", "PNG"],
        "rgb16": ["-depth", "16", "-define", "png:color-type=2"],
        "rgba16": ["-depth", "16", "-define", "png:color-type=6"],
    }.items():
        c.run(["convert", source, *args, c.path(f"png-{name}.png")], f"png-{name}.png")
    for w, h in [(1, 1), (1, 3000), (3000, 1), (2, 2), (7, 5), (4097, 3)]:
        c.save(picture(max(w, 8), max(h, 8)).resize((w, h)), f"png-size-{w}x{h}.png")

    # JPEG
    for name, options in {
        "444": {"subsampling": 0}, "422": {"subsampling": 1}, "420": {"subsampling": 2},
        "progressive": {"progressive": True}, "quality10": {"quality": 10},
        "optimised": {"optimize": True}, "restart": {"restart_marker_blocks": 4},
    }.items():
        c.save(rgb, f"jpg-{name}.jpg", tolerance=2.5, **options)
    c.save(grey, "jpg-grey.jpg", tolerance=1.0)
    c.save(grey, "jpg-grey-progressive.jpg", tolerance=1.0, progressive=True)
    c.save(rgb.convert("CMYK"), "jpg-cmyk.jpg", reference="pillow", tolerance=4.0)
    for orientation in range(1, 9):
        exif = Image.Exif()
        exif[0x0112] = orientation
        c.save(rgb, f"jpg-orientation{orientation}.jpg", tolerance=2.5, exif=exif, subsampling=0)
        c.save(base, f"png-orientation{orientation}.png", exif=exif)
        c.save(base, f"webp-orientation{orientation}.webp", exif=exif, lossless=True)
        c.save(rgb, f"tif-orientation{orientation}.tif", exif=exif)
    for w, h in [(1, 1), (8, 8), (9, 17), (17, 9), (1, 600), (600, 1), (15, 15), (33, 31)]:
        for sub in (0, 2):
            c.save(picture(max(w, 8), max(h, 8)).resize((w, h)).convert("RGB"),
                   f"jpg-size-{w}x{h}-s{sub}.jpg", tolerance=8.0, subsampling=sub)
    ppm = c.path("source.ppm")
    rgb.save(ppm)
    for name, args in {"arithmetic": ["-arithmetic"], "411": ["-sample", "4x1"],
                       "440": ["-sample", "1x2"]}.items():
        with open(c.path(f"jpg-{name}.jpg"), "wb") as out:
            if shutil.which("cjpeg") and subprocess.run(["cjpeg", *args, ppm], stdout=out).returncode == 0:
                c.add(f"jpg-{name}.jpg", tolerance=4.0)
    data = open(c.path("jpg-420.jpg"), "rb").read()
    open(c.path("jpg-trailing.jpg"), "wb").write(data + b"\x00junk" * 500)
    c.add("jpg-trailing.jpg", tolerance=2.5)

    # GIF
    pal = rgb.convert("P", palette=Image.ADAPTIVE)
    c.save(pal, "gif-still.gif")
    c.save(pal, "gif-transparent.gif", transparency=pal.getpixel((0, 0)))
    c.save(pal, "gif-interlaced.gif", interlace=True)
    frames = []
    for i in range(5):
        f = Image.new("RGBA", (64, 48), (0, 0, 0, 0))
        ImageDraw.Draw(f).rectangle([i * 10, i * 6, i * 10 + 20, i * 6 + 18], fill=(255, i * 50, 0, 255))
        frames.append(f)
    for disposal in (1, 2, 3):
        c.save(frames[0], f"gif-anim-dispose{disposal}.gif", save_all=True,
               append_images=frames[1:], duration=40, loop=0, disposal=disposal)
    c.save(frames[0], "png-anim.png", save_all=True, append_images=frames[1:], duration=40)
    c.save(frames[0], "webp-anim.webp", save_all=True, append_images=frames[1:],
           duration=40, lossless=True)

    # WebP
    c.save(rgb, "webp-lossy.webp", tolerance=2.5, quality=80)
    c.save(base, "webp-lossy-alpha.webp", tolerance=3.0, quality=80)
    c.save(base, "webp-lossless.webp", lossless=True)
    c.save(rgb, "webp-lossless-rgb.webp", lossless=True)

    # BMP, ICO, TGA, PNM, QOI, farbfeld
    for name, image in {"24": rgb, "32": base, "8": rgb.convert("P"), "grey": grey,
                        "1": rgb.convert("1")}.items():
        c.save(image, f"bmp-{name}.bmp")
    for name, args in {"rle8": ["-compress", "RLE", "-colors", "200", "-type", "Palette"],
                       "v2": ["-define", "bmp:format=bmp2"], "v3": ["-define", "bmp:format=bmp3"],
                       "4bit": ["-colors", "16", "-type", "Palette"]}.items():
        c.run(["convert", opaque, *args, c.path(f"bmp-{name}.bmp")], f"bmp-{name}.bmp")
    icon = picture(256, 256)
    c.save(icon, "ico-multi.ico", sizes=[(16, 16), (48, 48), (256, 256)])
    c.save(icon.resize((32, 32)), "ico-small.ico")
    c.save(icon.resize((32, 32)), "ico-bmp.ico", bitmap_format="bmp")
    for name, image in {"rgb": rgb, "rgba": base, "grey": grey, "palette": rgb.convert("P")}.items():
        c.save(image, f"tga-{name}.tga")
        c.save(image, f"tga-{name}-rle.tga", compression="tga_rle")
    c.save(rgb, "tga-bottom-up.tga", orientation=-1)
    c.save(rgb, "pnm-p6.ppm")
    c.save(grey, "pnm-p5.pgm")
    c.save(rgb.convert("1"), "pnm-p4.pbm")
    for name, args in {"p3": ["-compress", "none"], "p6-16": ["-depth", "16"]}.items():
        c.run(["convert", opaque, *args, c.path(f"pnm-{name}.ppm")], f"pnm-{name}.ppm", "magick")
    c.run(["convert", source, c.path("pnm-p7.pam")], "pnm-p7.pam", "magick")
    c.run(["convert", source, c.path("qoi-rgba.qoi")], "qoi-rgba.qoi", "magick")
    c.run(["convert", source, c.path("ff-rgba.ff")], "ff-rgba.ff", "magick")

    # TIFF
    for name, options in {
        "raw": {}, "lzw": {"compression": "tiff_lzw"}, "deflate": {"compression": "tiff_adobe_deflate"},
        "packbits": {"compression": "packbits"},
        "predictor": {"compression": "tiff_lzw", "tiffinfo": {317: 2}},
    }.items():
        c.save(rgb, f"tif-{name}.tif", **options)
    c.save(rgb, "tif-jpeg.tif", tolerance=3.0, compression="jpeg")
    c.save(base, "tif-rgba.tif")
    c.save(grey, "tif-grey.tif")
    c.save(rgb.convert("1"), "tif-group4.tif", compression="group4")
    c.save(rgb.convert("P"), "tif-palette.tif")
    c.save(rgb.convert("CMYK"), "tif-cmyk.tif", tolerance=4.0)
    c.save(rgb, "tif-multipage.tif", save_all=True, append_images=[grey])
    for name, args in {
        "rgb16": ["-depth", "16"], "big-endian": ["-define", "tiff:endian=msb"],
        "tiled": ["-define", "tiff:tile-geometry=64x64"],
        "planar": ["-interlace", "Plane"], "float": ["-colorspace", "RGB", "-depth", "32", "-define", "quantum:format=floating-point"],
        "grey16": ["-colorspace", "gray", "-depth", "16"], "bigtiff": [],
        "zstd": ["-compress", "zstd"], "12bit": ["-depth", "12"],
    }.items():
        out = c.path(f"tif-{name}.tif")
        c.run(["convert", opaque, *args, ("TIFF64:" if name == "bigtiff" else "") + out],
              f"tif-{name}.tif", "source-rgb" if name == "float" else "magick", 1.5)

    # JPEG XL, Photoshop, high dynamic range
    for name, args in {"lossless": ["-d", "0"], "lossy": ["-d", "1"]}.items():
        c.run(["cjxl", *args, source, c.path(f"jxl-{name}.jxl")], f"jxl-{name}.jxl", "source",
              1.0 if name == "lossless" else 4.0)
    for name, args in {
        "rgb": [], "rgba": [], "grey": ["-colorspace", "gray", "-type", "grayscale"],
        "rgb16": ["-depth", "16"], "cmyk": ["-colorspace", "CMYK"],
        "raw": ["-compress", "none"],
    }.items():
        src = source if name == "rgba" else opaque
        c.run(["convert", src, *args, c.path(f"psd-{name}.psd")], f"psd-{name}.psd", "magick", 3.0)
    c.run(["convert", opaque, c.path("layers.png"), source, c.path("psd-layers.psd")], "psd-layers.psd", "magick")
    c.run(["convert", opaque, c.path("psb.psb")], "psb.psb", "magick")
    c.run(["convert", opaque, "-colorspace", "RGB", c.path("exr-rgb.exr")], "exr-rgb.exr", "source-rgb", 3.0)
    c.run(["convert", opaque, c.path("hdr-rgb.hdr")], "hdr-rgb.hdr", "source-rgb", 4.0)

    # Embedded colour profiles must be converted to sRGB
    profiles = "/usr/share/color/icc/colord"
    for profile in ("AdobeRGB1998", "ProPhotoRGB"):
        path = os.path.join(profiles, profile + ".icc")
        if not os.path.exists(path):
            continue
        icc = open(path, "rb").read()
        managed = ImageCms.profileToProfile(rgb, path, ImageCms.createProfile("sRGB"), outputMode="RGB")
        managed.save(c.path(f"managed-{profile}.png"))
        for ext, options in {"jpg": {"subsampling": 0, "quality": 95}, "png": {},
                             "webp": {"lossless": True}, "tif": {}}.items():
            name = f"icc-{profile}.{ext}"
            rgb.save(c.path(name), icc_profile=icc, **options)
            c.add(name, f"managed-{profile}", 2.5)

    for name, path, mode in [
        ("grey", "/usr/share/color/icc/ghostscript/ps_gray.icc", "L"),
        ("cmyk", "/usr/share/color/icc/colord/FOGRA39L_coated.icc", "CMYK"),
    ]:
        if not os.path.exists(path):
            continue
        image = rgb.convert(mode)
        managed = ImageCms.profileToProfile(image, path, ImageCms.createProfile("sRGB"), outputMode="RGB")
        managed.save(c.path(f"managed-{name}.png"))
        # CMYK profiles are honoured in JPEG, the usual carrier
        for ext in ("jpg", "tif", "png") if mode == "L" else ("jpg",):
            file = f"icc-{name}.{ext}"
            image.save(c.path(file), icc_profile=open(path, "rb").read())
            c.add(file, f"managed-{name}", 4.0)

    # Names that have tripped software up
    for name in ["space name.png", "ünïcodé-写真.png", "UPPER.PNG", "no-extension",
                 "wrong-extension.jpg", "quote'\".png", "percent%20.png", "-dash.png",
                 "x" * 200 + ".png"]:
        shutil.copy(source, c.path(name))
        c.add(name, "source")
    return c.cases


def reference_frames(path, kind, folder):
    if kind == "pillow":
        return pillow_frames(path)
    if kind == "magick":
        return magick_frames(path)
    name = {"source": "source.png", "source-rgb": "source-rgb.png"}.get(kind, kind + ".png")
    return pillow_frames(os.path.join(folder, name))


def main():
    folder = os.path.abspath(sys.argv[1])
    os.makedirs(folder, exist_ok=True)
    core = Core()
    cases = generate(folder)
    failures = []
    for path, kind, tolerance in cases:
        name = os.path.basename(path)
        try:
            expected = reference_frames(path, kind, folder)
        except Exception as e:  # the reference could not read it
            print(f"  (no reference: {name}: {type(e).__name__})")
            continue
        status, got = core.load(path)
        if status:
            failures.append((name, "unsupported" if status == 1 else "failed to decode"))
            continue
        if len(got) != len(expected):
            failures.append((name, f"{len(got)} frames, expected {len(expected)}"))
        elif got[0].shape != expected[0].shape:
            failures.append((name, f"size {got[0].shape[1::-1]}, expected {expected[0].shape[1::-1]}"))
        else:
            worst = max(np.abs(a.astype(int) - b.astype(int)).mean() for a, b in zip(got, expected))
            if worst > tolerance:
                failures.append((name, f"pixels differ by {worst:.1f} on average"))
    # Cut-off and damaged files must give a picture or an error, never crash.
    damaged = 0
    for path, _, _ in cases:
        data = open(path, "rb").read()
        for keep in (0, 1, 12, len(data) // 3, len(data) - 7):
            target = os.path.join(folder, "cut" + os.path.splitext(path)[1])
            open(target, "wb").write(data[: max(keep, 0)])
            core.load(target)
            damaged += 1
    print(f"{damaged} cut-off files survived")
    for name, why in failures:
        print(f"FAIL {name[:60]}: {why}")
    print(f"{len(cases) - len(failures)}/{len(cases)} cases match")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
