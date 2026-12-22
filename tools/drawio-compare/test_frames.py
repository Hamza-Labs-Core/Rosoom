# SPDX-License-Identifier: MPL-2.0
"""Check the 1x, 16px-border export against the pinned benchmark inputs."""
import sys
from pathlib import Path

from PIL import Image


def check_frames(directory: Path) -> None:
    # Use the actual batch output, including the external fixtures fetched in CI.
    for name, expected in {
        "02-connectors-styles": (776, 480),
        "03-connectors-obstacles": (735, 451),
        "05-edge-labels": (726, 292),
        "09-arabic-rtl-flow": (691, 268),
        "ext-mindmap": (2137, 1492),
        "ext-sequence": (995, 665),
    }.items():
        with Image.open(directory / f"{name}.png") as image:
            if image.size != expected:
                raise AssertionError(f"{name} frame {image.size}, expected {expected}")


if __name__ == "__main__":
    check_frames(Path(sys.argv[1]))
