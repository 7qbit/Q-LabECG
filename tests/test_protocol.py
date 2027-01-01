import struct
import unittest

from kardia import protocol
from kardia.stats import summarize


class ProtocolTest(unittest.TestCase):
    def test_start_command_public_vector(self):
        self.assertEqual(protocol.start_command("Kardia6L"), b"M2 Kd8a179a137775575")

    def test_decode_signed_little_endian(self):
        payload = struct.pack("<4h", -32768, 32767, 1, -2)
        self.assertEqual(protocol.decode(payload), [(-32768, 32767), (1, -2)])

    def test_decode_rejects_bad_length(self):
        for bad in (b"", b"\x00" * 35):
            with self.assertRaises(ValueError):
                protocol.decode(bad)

    def test_derived_leads(self):
        self.assertEqual(protocol.derive(2, 6), (2, 6, 4, -4, -1, 5))

    def test_rate(self):
        packets = [(n * 30_000_000, bytes(36)) for n in range(100)]
        self.assertEqual(summarize(packets)["rate_hz"], 300.0)


if __name__ == "__main__":
    unittest.main()
