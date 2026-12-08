#!/usr/bin/env python3
"""Generate and inspect macOS Finder .DS_Store files for DMG installers.

Uses only the Python 3 standard library (no third-party packages and no
Finder/AppleScript GUI automation) so DMG window layout generation is
deterministic and headless-safe on local macOS hosts and GitHub Actions
macOS runners.
"""

import argparse
import os
import plistlib
import struct
import sys
from pathlib import Path

MAC_EPOCH_OFFSET = 2082844800  # seconds between 1904-01-01 and 1970-01-01
TITLEBAR_HEIGHT = 28


def _stat_birthtime(st: os.stat_result) -> int:
    return int(getattr(st, "st_birthtime", st.st_mtime))


def make_alias_v2(mount_point: Path, volume_name: str, rel_background: str) -> bytes:
    """Build a macOS Classic Alias Record v2 pointing to a file on an HFS+ DMG volume."""
    mount_point = mount_point.resolve()
    rel_parts = [p for p in Path(rel_background).parts if p not in ("", "/")]
    if not rel_parts:
        raise ValueError("Background relative path must not be empty")

    target_path = mount_point.joinpath(*rel_parts)
    if not target_path.is_file():
        raise FileNotFoundError(f"Background image not found on mounted volume: {target_path}")

    vol_stat = os.stat(mount_point)
    parent_path = target_path.parent
    parent_stat = os.stat(parent_path)
    target_stat = os.stat(target_path)

    vol_date = (_stat_birthtime(vol_stat) + MAC_EPOCH_OFFSET) & 0xFFFFFFFF
    target_date = (_stat_birthtime(target_stat) + MAC_EPOCH_OFFSET) & 0xFFFFFFFF

    target_name = rel_parts[-1]
    parent_name = rel_parts[-2] if len(rel_parts) >= 2 else volume_name

    # Collect intermediate parent directory CNIDs from immediate parent up to (excluding) root
    cnids: list[int] = []
    cur = parent_path
    while cur != mount_point and cur != cur.parent:
        cnids.append(os.stat(cur).st_ino & 0xFFFFFFFF)
        cur = cur.parent

    vol_name_b = volume_name.encode("mac_roman", errors="replace")[:27]
    target_name_b = target_name.encode("mac_roman", errors="replace")[:63]
    parent_name_b = parent_name.encode("mac_roman", errors="replace")[:63]

    extras = bytearray()

    def add_tag(tag_id: int, data: bytes) -> None:
        extras.extend(struct.pack(">hH", tag_id, len(data)))
        extras.extend(data)
        if len(data) & 1:
            extras.append(0)

    # Tag 0: parent folder name (MacRoman)
    add_tag(0, parent_name_b)
    # Tag 1: CNID path (parent CNIDs from immediate parent upward)
    if cnids:
        add_tag(1, b"".join(struct.pack(">I", c) for c in cnids))
    # Tag 2: Carbon colon-separated path
    carbon_path = ":".join([volume_name, *rel_parts]).encode("mac_roman", errors="replace")
    add_tag(2, carbon_path)
    # Tag 14: Unicode target filename (UTF-16BE with char count prefix)
    u_target = target_name.encode("utf-16-be")
    add_tag(14, struct.pack(">H", len(u_target) // 2) + u_target)
    # Tag 15: Unicode volume name (UTF-16BE with char count prefix)
    u_vol = volume_name.encode("utf-16-be")
    add_tag(15, struct.pack(">H", len(u_vol) // 2) + u_vol)
    # Tag 18: POSIX path relative to volume root
    rel_posix = "/" + "/".join(rel_parts)
    add_tag(18, rel_posix.encode("utf-8"))
    # Tag 19: Canonical Finder volume mount path
    add_tag(19, f"/Volumes/{volume_name}".encode("utf-8"))
    # End sentinel (-1)
    extras.extend(struct.pack(">hH", -1, 0))

    total_len = 150 + len(extras)
    header = struct.pack(
        ">4sHHH B27s I 2s H I B63s I I 4s 4s h h I H 10s",
        b"\x00\x00\x00\x00",                # user/app info
        total_len,                           # total alias length
        2,                                   # alias record version 2
        0,                                   # kind = file
        len(vol_name_b),                     # volume name length
        vol_name_b.ljust(27, b"\x00"),       # volume name (padded to 27)
        vol_date,                            # volume creation date
        b"H+",                               # HFS+ filesystem signature
        5,                                   # disk type (other/removable disk image)
        parent_stat.st_ino & 0xFFFFFFFF,     # parent folder CNID
        len(target_name_b),                  # target filename length
        target_name_b.ljust(63, b"\x00"),    # target filename (padded to 63)
        target_stat.st_ino & 0xFFFFFFFF,     # target CNID
        target_date,                         # target creation date
        b"\x00\x00\x00\x00",                 # file type
        b"\x00\x00\x00\x00",                 # file creator
        -1,                                  # nlvl_from
        -1,                                  # nlvl_to
        0x00000D02,                          # volume attributes
        0,                                   # volume fs id
        b"\x00" * 10,                        # reserved
    )
    if len(header) != 150:
        raise AssertionError(f"Expected 150-byte alias header, got {len(header)}")
    return header + bytes(extras)


def encode_record(filename: str, structure_id: bytes, data_type: bytes, value: object) -> bytes:
    """Encode a single .DS_Store B-tree record."""
    if len(structure_id) != 4 or len(data_type) != 4:
        raise ValueError("structure_id and data_type must be 4-byte ASCII FourCCs")

    name_u16 = filename.encode("utf-16-be")
    out = bytearray()
    out.extend(struct.pack(">I", len(name_u16) // 2))
    out.extend(name_u16)
    out.extend(structure_id)
    out.extend(data_type)

    if data_type == b"blob":
        assert isinstance(value, (bytes, bytearray))
        out.extend(struct.pack(">I", len(value)))
        out.extend(value)
    elif data_type in (b"long", b"shor"):
        assert isinstance(value, int)
        out.extend(struct.pack(">I", value & 0xFFFFFFFF))
    elif data_type == b"bool":
        out.append(1 if value else 0)
    elif data_type == b"type":
        assert isinstance(value, (bytes, bytearray)) and len(value) == 4
        out.extend(value)
    elif data_type == b"ustr":
        assert isinstance(value, str)
        u = value.encode("utf-16-be")
        out.extend(struct.pack(">I", len(u) // 2))
        out.extend(u)
    else:
        raise ValueError(f"Unsupported DS_Store data_type: {data_type!r}")
    return bytes(out)


def build_ds_store_bytes(records: list[tuple[str, bytes, bytes, object]]) -> bytes:
    """Pack sorted records into a valid Apple Buddy-allocated .DS_Store binary."""
    # Sort strictly by (lowercase filename, raw 4-byte structure ID)
    sorted_records = sorted(records, key=lambda r: (r[0].lower(), r[1]))

    # Build B-tree single leaf node (4096-byte page at buddy offset 0x1000, k=12)
    leaf = bytearray()
    leaf.extend(struct.pack(">II", 0, len(sorted_records)))  # next_id=0 (leaf), record_count
    for filename, structure_id, data_type, value in sorted_records:
        leaf.extend(encode_record(filename, structure_id, data_type, value))

    page_size = 4096
    if len(leaf) > page_size:
        raise ValueError(f".DS_Store leaf node overflow ({len(leaf)} > {page_size} bytes)")
    leaf.extend(b"\x00" * (page_size - len(leaf)))

    # Block 1: DSDB B-tree superblock (20 bytes inside 32-byte block at 0x0020, k=5)
    dsdb = struct.pack(">IIIII", 2, 0, len(sorted_records), 1, page_size)
    dsdb_block = dsdb.ljust(32, b"\x00")

    # Block 0: Root allocator block at buddy offset 0x0800 (2048 bytes, k=11)
    # Block addresses: (buddy_offset & ~0x1F) | log2_size
    block_addresses = [0] * 256
    block_addresses[0] = 0x0800 | 11  # root allocator (2048 bytes)
    block_addresses[1] = 0x0020 | 5   # DSDB superblock (32 bytes)
    block_addresses[2] = 0x1000 | 12  # B-tree leaf node (4096 bytes)

    root = bytearray()
    root.extend(struct.pack(">II", 3, 0))  # num_blocks=3, unknown=0
    for addr in block_addresses:
        root.extend(struct.pack(">I", addr))

    # TOC: 1 entry ("DSDB" -> block 1)
    root.extend(struct.pack(">I", 1))
    root.append(4)
    root.extend(b"DSDB")
    root.extend(struct.pack(">I", 1))

    # 32 buddy free lists partitioning the remainder of the 2^31 virtual buddy space
    # (matching Apple Finder's Buddy Allocator invariant; file size stays 8196 bytes).
    free_lists: dict[int, list[int]] = {
        6: [0x0040],
        7: [0x0080],
        8: [0x0100],
        9: [0x0200],
        10: [0x0400],
    }
    for k in range(13, 31):
        free_lists[k] = [1 << k]
    for k in range(32):
        entries = free_lists.get(k, [])
        root.extend(struct.pack(">I", len(entries)))
        for off in entries:
            root.extend(struct.pack(">I", off))

    root_size = len(root)
    if root_size > 2048:
        raise AssertionError(f"Root allocator block overflow: {root_size} > 2048")

    # Assemble 8192-byte buddy region + 4-byte file alignment header
    buddy = bytearray(8192)
    # Buddy header at buddy offset 0x0000 (32 bytes)
    buddy[0:32] = struct.pack(">4sIII16s", b"Bud1", 0x0800, root_size, 0x0800, b"\x00" * 16)
    buddy[0x0020:0x0040] = dsdb_block
    buddy[0x0800:0x0800 + root_size] = root
    buddy[0x1000:0x2000] = leaf

    return struct.pack(">I", 1) + bytes(buddy)


def dump_ds_store(path: Path) -> None:
    """Parse and print records from a .DS_Store file for verification."""
    data = path.read_bytes()
    if len(data) < 36 or data[4:8] != b"Bud1":
        raise ValueError(f"Not a valid .DS_Store file: {path}")

    buddy = data[4:]
    root_off, root_size, root_off2 = struct.unpack(">III", buddy[4:16])
    if root_off != root_off2:
        raise ValueError("Corrupt .DS_Store Buddy header (mismatched root offsets)")

    pos = root_off
    num_blocks, _ = struct.unpack(">II", buddy[pos:pos + 8])
    pos += 8
    offsets = []
    # Block table is padded to multiples of 256 entries
    table_len = ((num_blocks + 255) // 256) * 256
    for i in range(table_len):
        val = struct.unpack(">I", buddy[pos:pos + 4])[0]
        pos += 4
        if i < num_blocks:
            offsets.append((val & ~0x1F, 1 << (val & 0x1F)))

    toc_count = struct.unpack(">I", buddy[pos:pos + 4])[0]
    pos += 4
    toc: dict[str, int] = {}
    for _ in range(toc_count):
        nlen = buddy[pos]
        pos += 1
        name = buddy[pos:pos + nlen].decode("ascii")
        pos += nlen
        blk_id = struct.unpack(">I", buddy[pos:pos + 4])[0]
        pos += 4
        toc[name] = blk_id

    dsdb_off, dsdb_sz = offsets[toc["DSDB"]]
    root_node, levels, rec_count, node_count, page_size = struct.unpack(
        ">IIIII", buddy[dsdb_off:dsdb_off + 20]
    )
    print(f"DS_Store: {path} ({len(data)} bytes)")
    print(f"  DSDB: root_node={root_node}, levels={levels}, records={rec_count}, nodes={node_count}, page_size={page_size}")

    def read_node(node_id: int) -> None:
        noff, nsz = offsets[node_id]
        buf = buddy[noff:noff + nsz]
        p = 0
        mode, count = struct.unpack(">II", buf[p:p + 8])
        p += 8
        for _ in range(count):
            if mode != 0:
                child = struct.unpack(">I", buf[p:p + 4])[0]
                p += 4
                read_node(child)
            name_chars = struct.unpack(">I", buf[p:p + 4])[0]
            p += 4
            fname = buf[p:p + name_chars * 2].decode("utf-16-be")
            p += name_chars * 2
            struct_id = buf[p:p + 4].decode("ascii")
            dtype = buf[p + 4:p + 8].decode("ascii")
            p += 8
            if dtype == "blob":
                blen = struct.unpack(">I", buf[p:p + 4])[0]
                p += 4
                blob = buf[p:p + blen]
                p += blen
                if struct_id in ("bwsp", "icvp"):
                    parsed = plistlib.loads(blob)
                    summary = {
                        k: (f"<bytes len={len(v)}>" if isinstance(v, bytes) else v)
                        for k, v in parsed.items()
                    }
                    print(f"  [{fname}] {struct_id} ({dtype}, {blen}B): {summary}")
                elif struct_id == "Iloc" and len(blob) >= 8:
                    ix, iy = struct.unpack(">II", blob[:8])
                    print(f"  [{fname}] {struct_id} ({dtype}): x={ix}, y={iy}")
                else:
                    print(f"  [{fname}] {struct_id} ({dtype}): <{blen} bytes>")
            elif dtype in ("long", "shor"):
                val = struct.unpack(">I", buf[p:p + 4])[0]
                p += 4
                print(f"  [{fname}] {struct_id} ({dtype}): {val}")
            elif dtype == "bool":
                val = bool(buf[p])
                p += 1
                print(f"  [{fname}] {struct_id} ({dtype}): {val}")
            elif dtype == "type":
                val = buf[p:p + 4].decode("ascii")
                p += 4
                print(f"  [{fname}] {struct_id} ({dtype}): {val}")
            elif dtype == "ustr":
                ulen = struct.unpack(">I", buf[p:p + 4])[0]
                p += 4
                val = buf[p:p + ulen * 2].decode("utf-16-be")
                p += ulen * 2
                print(f"  [{fname}] {struct_id} ({dtype}): {val!r}")
            else:
                raise ValueError(f"Unknown dtype {dtype}")
        if mode != 0:
            read_node(mode)

    read_node(root_node)


def parse_item_spec(spec: str) -> tuple[str, int, int]:
    parts = spec.rsplit(":", 2)
    if len(parts) != 3:
        raise argparse.ArgumentTypeError(f"Invalid --item spec {spec!r}; expected Name:X:Y")
    name, sx, sy = parts
    return name, int(sx), int(sy)


def main() -> int:
    parser = argparse.ArgumentParser(description="Generate or inspect a DMG .DS_Store file.")
    parser.add_argument("--dump", type=Path, help="Inspect an existing .DS_Store file and exit.")
    parser.add_argument("--mount-point", type=Path, help="Mounted read-write HFS+ DMG volume path.")
    parser.add_argument("--volume-name", default="MarkVerse", help="DMG volume name.")
    parser.add_argument(
        "--background",
        default=".background/background.tiff",
        help="Background image path relative to volume root.",
    )
    parser.add_argument("--window-x", type=int, default=200)
    parser.add_argument("--window-y", type=int, default=260)
    parser.add_argument("--window-width", type=int, default=660)
    parser.add_argument("--window-height", type=int, default=400)
    parser.add_argument("--icon-size", type=int, default=128)
    parser.add_argument("--text-size", type=int, default=13)
    parser.add_argument(
        "--item",
        action="append",
        type=parse_item_spec,
        default=[],
        help="Icon position as Name:X:Y (repeatable).",
    )
    args = parser.parse_args()

    if args.dump is not None:
        dump_ds_store(args.dump)
        return 0

    if args.mount_point is None:
        parser.error("--mount-point is required unless --dump is specified")

    alias_bytes = make_alias_v2(args.mount_point, args.volume_name, args.background)

    bwsp_dict = {
        "ContainerShowSidebar": False,
        "ShowPathbar": False,
        "ShowSidebar": False,
        "ShowStatusBar": False,
        "ShowTabView": False,
        "ShowToolbar": False,
        "WindowBounds": (
            f"{{{{{args.window_x}, {args.window_y}}}, "
            f"{{{args.window_width}, {args.window_height + TITLEBAR_HEIGHT}}}}}"
        ),
    }

    icvp_dict = {
        "arrangeBy": "none",
        "backgroundColorBlue": 1.0,
        "backgroundColorGreen": 1.0,
        "backgroundColorRed": 1.0,
        "backgroundImageAlias": alias_bytes,
        "backgroundType": 2,
        "gridOffsetX": 0.0,
        "gridOffsetY": 0.0,
        "gridSpacing": 100.0,
        "iconSize": float(args.icon_size),
        "labelOnBottom": True,
        "showIconPreview": True,
        "showItemInfo": False,
        "textSize": float(args.text_size),
        "viewOptionsVersion": 1,
    }

    bwsp_blob = plistlib.dumps(bwsp_dict, fmt=plistlib.FMT_BINARY)
    icvp_blob = plistlib.dumps(icvp_dict, fmt=plistlib.FMT_BINARY)
    bkgd_blob = b"PctB" + struct.pack(">I4x", len(alias_bytes))

    records: list[tuple[str, bytes, bytes, object]] = [
        (".", b"BKGD", b"blob", bkgd_blob),
        (".", b"bwsp", b"blob", bwsp_blob),
        (".", b"icvp", b"blob", icvp_blob),
        (".", b"pict", b"blob", alias_bytes),
        (".", b"vSrn", b"long", 1),
        (".", b"vstl", b"type", b"icnv"),
    ]

    for name, ix, iy in args.item:
        iloc_blob = struct.pack(">II6s2s", ix, iy, b"\xff\xff\xff\xff\xff\xff", b"\x00\x00")
        records.append((name, b"Iloc", b"blob", iloc_blob))

    ds_store_path = args.mount_point / ".DS_Store"
    ds_store_path.write_bytes(build_ds_store_bytes(records))
    return 0


if __name__ == "__main__":
    sys.exit(main())
