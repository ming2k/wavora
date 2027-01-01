"""Wrap the shared brand's exported PNG sizes in a Windows icon container."""
from pathlib import Path
import struct
import sys

windows = Path(__file__).resolve().parents[1]
sizes = (16, 24, 32, 48, 64, 128, 256)
header = struct.pack("<HHH", 0, 1, len(sizes))
images = bytearray()
for size in sizes:
    directory = windows.parent / f"linux/icons/hicolor/{size}x{size}/apps"
    png = (directory / "com.hihusky.wavora.png").read_bytes()
    if struct.unpack(">II", png[16:24]) != (size, size):
        raise ValueError(f"Unexpected icon dimensions at {directory}")
    header += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32,
                          len(png), 6 + 16 * len(sizes) + len(images))
    images.extend(png)
path = windows / "wavora.ico"
if "--check" in sys.argv:
    if path.read_bytes() != header + images:
        sys.exit("Regenerate wavora.ico with platforms/windows/scripts/icon.py")
else:
    path.write_bytes(header + images)
