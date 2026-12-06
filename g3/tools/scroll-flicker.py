#!/usr/bin/env python3
"""Looks for flicker in a screen recording of scrolling.

    python g3/tools/scroll-flicker.py recording.mp4 [--region x0,y0,x1,y1]
        [--lines x0,x1] [--period 105] [--verbose]

A scroll moves content and changes nothing else. For every recorded frame
this finds how far the scrolled region moved since the frame before (the
best vertical shift) and how much of it that shift does not explain: content
that appears, vanishes or is drawn differently from one frame to the next is
what the eye sees as flicker. With --lines it also measures every thin
horizontal line (list separators, borders) down a column clear of text: how
many pixel rows thick and how dark each is drawn, and where one is missing
from a list of rows --period pixels apart. A line drawn the same in every
frame does not shimmer.

Record with `adb shell screenrecord` (or `smoothness.mjs --video`). The
recorder drops frames and encodes them lossily: a pixel or two of difference
at an edge is the codec, and a run that finds no unexplained change in the
frames it did record says nothing about the ones it dropped. For exact
pixels take `adb exec-out screencap -p` captures during a slow drag and pass
their folder instead of a video.

Needs ffmpeg (for a video), numpy and Pillow.
"""

import argparse
import collections
import glob
import os
import subprocess
import sys
import tempfile

import numpy as np
from PIL import Image


def frames_of(source, folder):
    """The frames of a video (extracted to `folder`), or the PNGs in a folder."""
    if os.path.isdir(source):
        return sorted(glob.glob(os.path.join(source, "*.png")))
    subprocess.run(
        ["ffmpeg", "-v", "quiet", "-i", source, "-vsync", "passthrough",
         os.path.join(folder, "f%05d.png")],
        check=True,
    )
    return sorted(glob.glob(os.path.join(folder, "f*.png")))


def gray(path):
    return np.asarray(Image.open(path).convert("L"), dtype=np.float32)


def best_shift(prev, cur, limit):
    """The vertical shift s with cur[y] == prev[y + s] that leaves the least
    difference, found on row means and confirmed on whole rows: (s, mean
    difference, share of pixels off by more than 40, the difference)."""
    rows_prev, rows_cur = prev.mean(axis=1), cur.mean(axis=1)
    best = None
    for s in range(-limit, limit + 1):
        a, b = (rows_prev[s:], rows_cur[: len(rows_cur) - s]) if s >= 0 else (rows_prev[:s], rows_cur[-s:])
        if len(a) < len(rows_prev) // 6:
            continue
        d = np.abs(a - b).mean()
        if best is None or d < best[1]:
            best = (s, d)
    s = best[0]
    a, b = (prev[s:], cur[: len(cur) - s]) if s >= 0 else (prev[:s], cur[-s:])
    diff = np.abs(a - b)
    return s, float(diff.mean()), float((diff > 40).mean()), diff


def lines_in(column):
    """Each dark horizontal line in a column profile: (top, rows thick, darkness)."""
    background = np.median(column)
    lines, y = [], 0
    while y < len(column):
        if column[y] < background - 2:
            top, darkest = y, 0.0
            while y < len(column) and column[y] < background - 2:
                darkest = max(darkest, background - column[y])
                y += 1
            lines.append((top, y - top, float(darkest)))
        y += 1
    return lines


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("source", help="a video, or a folder of PNG captures")
    parser.add_argument("--region", help="x0,y0,x1,y1 of the scrolling content (default: all of it)")
    parser.add_argument("--lines", help="x0,x1 of a column clear of text, to measure thin lines in")
    parser.add_argument("--period", type=int, default=0, help="rows are this many pixels apart (to find missing lines)")
    parser.add_argument("--limit", type=int, default=1200, help="largest shift to look for, in pixels")
    parser.add_argument("--verbose", action="store_true", help="a line per frame")
    args = parser.parse_args()

    with tempfile.TemporaryDirectory() as folder:
        files = frames_of(args.source, folder)
        if len(files) < 2:
            sys.exit("fewer than two frames")
        first = gray(files[0])
        x0, y0, x1, y1 = (map(int, args.region.split(","))) if args.region else (0, 0, first.shape[1], first.shape[0])

        moving = flickering = 0
        prev = None
        line_counts = collections.Counter()
        faint = missing = line_total = 0
        for index, path in enumerate(files):
            image = gray(path)
            region = image[y0:y1, x0:x1]
            if prev is not None:
                shift, residual, changed, diff = best_shift(prev, region, args.limit)
                if shift != 0:
                    moving += 1
                # More than 0.4% of the region off by more than 40 levels after the
                # shift: something besides the scroll changed.
                unexplained = changed > 0.004
                flickering += unexplained
                if args.verbose or unexplained:
                    rows = np.where((diff > 40).mean(axis=1) > 0.02)[0]
                    where = f" rows {rows.min() + y0}-{rows.max() + y0}" if len(rows) else ""
                    print(f"frame {index:4d}: moved {shift:5d}px, unexplained {changed * 100:5.2f}%{where}"
                          + ("   <<<" if unexplained else ""))
            prev = region

            if args.lines:
                c0, c1 = map(int, args.lines.split(","))
                found = lines_in(image[y0:y1, c0:c1].mean(axis=1))
                for _, thick, dark in found:
                    line_total += 1
                    line_counts[(thick, int(round(dark / 5) * 5))] += 1
                    faint += dark < 20
                if args.period:
                    tops = [top for top, _, dark in found if dark >= 20]
                    missing += sum(1 for a, b in zip(tops, tops[1:]) if b - a > args.period * 1.5)

        print(f"{len(files)} frames, {moving} of them scrolled; "
              f"{flickering} with change a scroll does not explain")
        if args.lines:
            common = ", ".join(f"{thick} rows at {dark}: {n}" for (thick, dark), n in line_counts.most_common(6))
            print(f"{line_total} thin lines: {common}")
            print(f"faint (darkness under 20): {faint}" + (f"; missing between rows: {missing}" if args.period else ""))


if __name__ == "__main__":
    main()
