#!/usr/bin/env python3
"""生成 tests/fixtures/sample-color.pdf：单页、纯红/绿/蓝三块色块。

为什么需要它：其余 fixture 都是白底黑字，红绿蓝三通道数值恒等——拿它们比对
「BGRA 与 PNG 同像素」时，即使把通道顺序写反（红蓝互换）也全绿。这块样张
让「换对了没有」真的可测。
"""

from pathlib import Path


def build() -> bytes:
    objects: list[bytes] = []

    def add(body: str | bytes) -> int:
        index = len(objects) + 1
        body_bytes = body.encode("latin-1") if isinstance(body, str) else body
        objects.append(
            f"{index} 0 obj\n".encode("ascii") + body_bytes + b"\nendobj\n"
        )
        return index

    add("<< /Type /Catalog /Pages 2 0 R >>")
    add("<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
    add(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] "
        "/Contents 4 0 R /Resources << >> >>"
    )
    # 上半红、左下绿、右下蓝：任意一个通道被换掉都能在像素值上看见。
    content = (
        b"1 0 0 rg\n0 100 200 100 re f\n"
        b"0 1 0 rg\n0 0 100 100 re f\n"
        b"0 0 1 rg\n100 0 100 100 re f\n"
    )
    add(
        f"<< /Length {len(content)} >>\nstream\n".encode("ascii")
        + content
        + b"\nendstream"
    )

    out = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    offsets = []
    for obj in objects:
        offsets.append(len(out))
        out += obj

    xref_offset = len(out)
    out += b"xref\n0 5\n0000000000 65535 f \n"
    for offset in offsets:
        out += f"{offset:010d} 00000 n \n".encode("ascii")
    out += (
        f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\n"
        f"startxref\n{xref_offset}\n%%EOF\n"
    ).encode("ascii")
    return bytes(out)


def main() -> None:
    dest = Path(__file__).parent / "sample-color.pdf"
    dest.write_bytes(build())
    print(f"wrote {dest} ({dest.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
