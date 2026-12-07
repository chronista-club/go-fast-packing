#!/usr/bin/env python3
"""テスト用の下図 PDF を作る (依存なし)。

sample-house.gfp と同じ 7280 × 7280 の平屋を 1:100 で A4 横に描く。
壁は芯 ± t/2 の 2 本線 (外壁 150 mm / 線幅 0.6 pt、間仕切 120 mm / 線幅 0.3 pt)、
寸法文字 "1820" を等間隔に 4 つ (cad-pdf の縮尺検出 Strategy A が拾う)、縮尺文字 "1/100"。

    python3 make_house_pdf.py            # house-1-100.pdf / house-1-100-rot90.pdf / house-1-100-windows.pdf を書く
"""
from pathlib import Path

PT_PER_MM_PAPER = 72 / 25.4
SCALE = 100  # 1:100
K = PT_PER_MM_PAPER / SCALE  # 実寸 mm → pt
ORIGIN = (200.0, 150.0)  # 建物の左下 (表示座標 pt)

WALLS = [
    # (x1, y1, x2, y2) mm, 厚さ mm, 線幅 pt
    ((0, 0, 7280, 0), 150, 0.6),
    ((7280, 0, 7280, 7280), 150, 0.6),
    ((7280, 7280, 0, 7280), 150, 0.6),
    ((0, 7280, 0, 0), 150, 0.6),
    ((3640, 0, 3640, 4550), 120, 0.3),
    ((0, 4550, 7280, 4550), 120, 0.3),
]
DIMS = [("1820", 200 + 10 + k * 1820 * K, 120) for k in range(4)]
TEXTS = DIMS + [("1/100", 600, 60), ("1F PLAN", 200, 420)]

# 窓の寸法の列 (青葉邸 2F の南面と同じ並び)。同じ値 (1,650 / 540) が離れて並ぶので、
# cad-pdf の Strategy A (同じ値が等間隔に並ぶ) は縮尺を取り違える。各文字は区間の中点
WINDOW_CHAIN = [995, 1650, 995, 540, 1650, 540, 540, 1650, 540]


def window_dims():
    out, at = [], 0
    for v in WINDOW_CHAIN:
        out.append((str(v), ORIGIN[0] + (at + v / 2) * K, 110))
        at += v
    return out


WINDOW_TEXTS = window_dims() + [("1/100", 600, 60), ("2F PLAN", 200, 420)]


def displayed_lines():
    out = []
    for (x1, y1, x2, y2), t, lw in WALLS:
        ax, ay, bx, by = (ORIGIN[0] + x1 * K, ORIGIN[1] + y1 * K, ORIGIN[0] + x2 * K, ORIGIN[1] + y2 * K)
        dx, dy = bx - ax, by - ay
        n = (dx * dx + dy * dy) ** 0.5
        nx, ny = -dy / n, dx / n
        h = t * K / 2
        for s in (+1, -1):
            out.append(((ax + nx * h * s, ay + ny * h * s, bx + nx * h * s, by + ny * h * s), lw))
    return out


def content(rot, texts=TEXTS):
    """表示座標 (横 842 × 595) → 回転前のページ座標に写して描く。"""
    W, H = 842.0, 595.0

    def to_page(x, y):
        if rot == 0:
            return x, y
        if rot == 90:  # 表示 (x_d, y_d) = (y, W' - x) の逆: 回転前の幅 W' = H
            return H - y, x
        raise ValueError(rot)

    ops = []
    for (x1, y1, x2, y2), lw in displayed_lines():
        (px1, py1), (px2, py2) = to_page(x1, y1), to_page(x2, y2)
        ops.append(f"{lw} w {px1:.3f} {py1:.3f} m {px2:.3f} {py2:.3f} l S")
    for s, x, y in texts:
        px, py = to_page(x, y)
        tm = "1 0 0 1" if rot == 0 else "0 1 -1 0"
        # x は文字の中心 (幅は Helvetica 8 pt の数字 4.448 pt × 字数)
        if texts is WINDOW_TEXTS:
            px -= 4.448 * len(s) / 2 if rot == 0 else 0
        ops.append(f"BT /F1 8 Tf {tm} {px:.3f} {py:.3f} Tm ({s}) Tj ET")
    return "\n".join(ops) + "\n"


def pdf(rot, texts=TEXTS):
    W, H = (842, 595) if rot == 0 else (595, 842)
    stream = content(rot, texts).encode("latin-1")
    objs = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        (f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {W} {H}] /Rotate {rot} "
         f"/Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>").encode(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        b"<< /Length " + str(len(stream)).encode() + b" >>\nstream\n" + stream + b"endstream",
    ]
    out = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    offsets = []
    for i, body in enumerate(objs, start=1):
        offsets.append(len(out))
        out += f"{i} 0 obj\n".encode() + body + b"\nendobj\n"
    xref = len(out)
    out += f"xref\n0 {len(objs) + 1}\n".encode() + b"0000000000 65535 f \n"
    for o in offsets:
        out += f"{o:010d} 00000 n \n".encode()
    out += f"trailer\n<< /Size {len(objs) + 1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode()
    return bytes(out)


if __name__ == "__main__":
    here = Path(__file__).parent
    (here / "house-1-100.pdf").write_bytes(pdf(0))
    (here / "house-1-100-rot90.pdf").write_bytes(pdf(90))
    (here / "house-1-100-windows.pdf").write_bytes(pdf(0, WINDOW_TEXTS))
    print("wrote house-1-100.pdf, house-1-100-rot90.pdf, house-1-100-windows.pdf")
