"""Build a small two-page fixture with no network access or external data."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile

def make_pdf():
    parts = [b"<< /Type /Catalog /Pages 2 0 R >>",
             b"<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>"]
    for ref in [6, 7]:
        parts.append(b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 700] "
                     b"/Resources << /Font << /F1 5 0 R >> >> /Contents %d 0 R >>" % ref)
    parts.append(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
    for line in ["Synthetic document DOI 10.1234/fixture generated in CI",
                 "Average operational energy reduction 84.7% in this example."]:
        stream = f"BT /F1 12 Tf 50 640 Td ({line}) Tj ET\n".encode()
        parts.append(b"<< /Length %d >>\nstream\n" % len(stream) + stream + b"endstream")
    data = b"%PDF-1.4\n"
    xref = b"xref\n0 8\n0000000000 65535 f \n"
    for n, part in enumerate(parts, 1):
        xref += f"{len(data):010d} 00000 n \n".encode()
        data += f"{n} 0 obj\n".encode() + part + b"\nendobj\n"
    return data + xref + b"trailer\n<< /Size 8 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % len(data)

def main(binary):
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / "test.pdf"
        data = make_pdf()
        path.write_bytes(data)
        report = json.loads(subprocess.check_output(
            [binary, "index-pdf", "https://doi.org/10.1234/fixture", path], timeout=30))
        assert report["status"] == "INDEXED", report["status"]
        assert report["sha256"] == hashlib.sha256(data).hexdigest()
        assert report["pages"][0]["page"] == 2
        assert report["pages"][0]["quantities"][0]["value"] == 84.7
        print("PDF extraction, page, identity, SHA-256 and value verified")

if __name__ == "__main__":
    main(sys.argv[1])
