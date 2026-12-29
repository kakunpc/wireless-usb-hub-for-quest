"""Inspect the fixed x64 release as data only. No installer code is run."""
from hashlib import sha256
import lzma
from pathlib import Path

vendor = Path("vendor")
package = (vendor / "USBip-0.9.8.1-x64.exe").read_bytes()
if sha256(package).hexdigest() != "38cad6d4432b52d5bb9409d9ad03b72fdffc4ada4cd3a48fbeca1a2752a8518a":
    raise SystemExit("Not the audited x64 package")

# Published Inno Setup archive layout for this digest only. The driver
# directory starts in the third solid data stream, after the VC runtime.
offset = 24694554
if package[offset:offset+5] != b"zlb\x1a\x16":
    raise SystemExit("Unexpected Inno stream")
stream = lzma.LZMADecompressor(format=lzma.FORMAT_RAW, filters=[
    {"id": lzma.FILTER_LZMA2, "dict_size": 8 << 20}
])
data = stream.decompress(package[offset+5:], max_length=1 << 20)
if not stream.eof or len(data) != 246972:
    raise SystemExit("Incomplete driver package")
for name, start, length, digest in [
    ("usbip2_filter", 0, 11425, "f259d60bdb5ad9d7a976418bfc9156b788dfcec9b67c8d05d036eb03fb18ffe1"),
    ("usbip2_ude", 75404, 11404, "84dd6cc5985857adf1514a9ee202210ff3ee1384c9be40fd49d6810e23e25f3a"),
]:
    catalog = data[start:start+length]
    if sha256(catalog).hexdigest() != digest or not all(
        (name + ext).encode("utf-16le") in catalog for ext in (".inf", ".sys")
    ):
        raise SystemExit("Catalog mismatch")
    (vendor / (name + ".cat")).write_bytes(catalog)

# The second header block contains the original SHA256 file digests.
block = package[24835333:24835333+1455]
header = lzma.LZMADecompressor(format=lzma.FORMAT_RAW, filters=[
    {"id": lzma.FILTER_LZMA1, "dict_size": 2 << 20}
]).decompress(block[9:], max_length=4096)
policy = Path("relay/desktop/driver.ps1").read_text(encoding="utf-8")
for pos in (129, 307):
    if len(header) != 2848 or header[pos:pos+32].hex() not in policy:
        raise SystemExit("Installed binary hash mismatch")
