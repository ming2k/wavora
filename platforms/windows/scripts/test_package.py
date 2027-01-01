"""Exercise Windows PE checks without starting a Windows process."""
from pathlib import Path
import tempfile
import unittest

from package import association_lines, check_architecture


def pe_header(machine):
    return b"MZ" + bytes(58) + (64).to_bytes(4, "little") + b"PE\0\0" + machine.to_bytes(2, "little")


class PayloadTests(unittest.TestCase):
    def test_native_and_mixed_payloads(self):
        for arch, native, wrong in (("x64", 0x8664, 0xAA64), ("arm64", 0xAA64, 0x8664)):
            with self.subTest(arch=arch), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                exe = root / "wavora.exe"
                plugin = root / "lib/gstreamer-1.0/audio.DLL"
                plugin.parent.mkdir(parents=True)
                exe.write_bytes(pe_header(native))
                plugin.write_bytes(pe_header(native))
                check_architecture(root, arch)
                plugin.write_bytes(pe_header(wrong))
                with self.assertRaisesRegex(SystemExit, "audio.DLL"):
                    check_architecture(root, arch)
                plugin.unlink()
                exe.write_bytes(pe_header(wrong))
                with self.assertRaisesRegex(SystemExit, "wavora.exe"):
                    check_architecture(root, arch)

    def test_explorer_verbs(self):
        lines = association_lines()
        extensions = [line.split('ValueName: "')[1].split('"')[0]
                      for line in lines if "Capabilities\\FileAssociations" in line]
        self.assertIn(".flac", extensions)
        for target in ["Directory", *(f"SystemFileAssociations\\{ext}" for ext in extensions)]:
            for verb in ("Play", "Enqueue"):
                key = f"Software\\Classes\\{target}\\shell\\Wavora.{verb}"
                entries = [line for line in lines if key in line]
                self.assertEqual(len(entries), 5)
                self.assertIn("uninsdeletekey", entries[0])
                self.assertIn(f'"""{{app}}\\bin\\wavora.exe"" --{verb.lower()} ""%1"""', entries[-1])
        self.assertFalse(any("UserChoice" in line for line in lines))

    def test_malformed_images(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for header in (b"", b"MZ", pe_header(0x8664)[:-1], b"MZ" + bytes(64)):
                (root / "scanner.exe").write_bytes(header)
                with self.assertRaisesRegex(SystemExit, "Invalid"):
                    check_architecture(root, "x64")


if __name__ == "__main__":
    unittest.main()
