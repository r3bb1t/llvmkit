"""Pin and decode the four references. Run with the Rust 1.96.0 rust-src component."""
from pathlib import Path
import re
import subprocess as sp
import tempfile

HERE = Path(__file__).resolve().parent
BASE = HERE.parent / "publication/kernel.rs"
RUST = ["rustc", "+1.96.0", "--edition=2024"]
OPT = ["-O", "-C", "overflow-checks=yes"]
LIB = Path(sp.check_output([*RUST, "--print", "sysroot"], text=True).strip()) / "lib/rustlib/src/rust/library"
NODE = LIB / "alloc/src/collections/btree/node.rs"


def build(tmp, debug):
    path = tmp / f"old{debug}.ll"
    sp.run([*RUST, *OPT, "-C", f"debuginfo={debug}", "--crate-type=lib",
            "--emit=llvm-ir", BASE, "-o", path], check=True)
    return path.read_text()


def trace(ir):
    body = ir.split("; kernel::Body::publish\n")[1].split("\n}")[0]
    assert body.count(" core::panicking::panic") == 4
    globals_ = dict(re.findall(r"^(@alloc_\w+) = (.+)$", ir, re.M))
    frames = dict(re.findall(r"^!(\d+) = (.+)$", ir, re.M))
    answer = {}
    pattern = r"^; (?:invoke|call) core::panicking::(panic\w*)\n(.*(?:\n +to label .*)?)"
    for name, text in re.findall(pattern, body, re.M):
        where = re.search(r"!dbg !([0-9]+)", text)
        stack = []
        while where:
            record = frames[where.group(1)]
            stack.append(int(re.search(r"line: (\d+)", record).group(1)))
            where = re.search(r"inlinedAt: !(\d+)", record)
        if name == "panic_in_cleanup":
            assert re.search(r"Tail as core::ops::drop::Drop>::drop\n +invoke [^\n]+\n +to label .* unwind label %terminate", body)
            assert re.search(r"terminate:.*\n.*landingpad.*\n.*filter.*\n; call core::panicking::panic_in_cleanup", body)
            print("Tail::drop unwinds during cleanup", stack)
            answer["cleanup"] = "terminate"
            continue
        assert name == "panic", name
        message, location = [globals_[k] for k in re.findall(r"@alloc_\w+", text)]
        file = globals_[re.search(r"@alloc_\w+", location).group()]
        assert "btree/node.rs" in file
        # The optimized Caller's Location includes file length, line, column.
        assert '16 x i8' in location
        data = re.search(r' c"([^"]+)"', location).group(1)
        raw = bytes(ord(ch) if ch else int(value, 16)
                    for value, ch in re.findall(r"\\([0-9a-fA-F]{2})|([^\\])", data))
        line, column = [int.from_bytes(raw[i:i+4], "little") for i in [8, 12]]
        source = NODE.read_text().splitlines()[line-1].strip()
        assertion = re.search(r'c"assertion failed: ([^"]+)"', message).group(1)
        assert f"assert!({assertion})" in source
        print(f"node.rs:{line}:{column}", source, stack)
        if line == 1876 and stack:
            assert 1297 in stack
        answer[line] = assertion
    assert set(answer) == {694, 1027, 1876, "cleanup"}
    return answer


def additional(ir):
    body = ir.split("; kernel::Body::publish\n")[1].split("\n}")[0]
    frames = dict(re.findall(r"^!(\d+) = (.+)$", ir, re.M))
    rows = body.splitlines()
    extra = []
    for i, row in enumerate(rows):
        if not re.search(r"^ +.*(?:@llvm\.trap\(|unwrap_failed|slice_index_fail)", row):
            continue
        at = re.search(r"!dbg !(\d+)", row + rows[i+1])
        stack = []
        while at:
            node = frames[at.group(1)]
            stack.append(int(re.search(r"line: (\d+)", node).group(1)))
            at = re.search(r"inlinedAt: !(\d+)", node)
        if "slice_index_fail" in row:
            site = next(n for n in (1259,1295,1299) if n in stack)
            assert site == 1299 or 1232 in stack
        elif "unwrap_failed" in row:
            site = next(n for n in (416,240) if n in stack)
        else:
            assert 22 in stack and 602 in stack
            site = "abort"
        assert stack[-1]==148
        extra.append(site)
        print("additional",site,stack)
    assert len(extra)==6 and set(extra)=={1259,1295,1299,416,240,"abort"}
    assert "empty internal node" in ir and "empty internal node" in NODE.read_text().splitlines()[1359]


def check_bounds():
    source = NODE.read_text()
    assert "const B: usize = 6;" in source
    assert "const CAPACITY: usize = 2 * B - 1;" in source
    # Finite arithmetic cross-check of the pinned splitpoint cases.
    # This is not a proof about arbitrary tree code or allocator behavior.
    for index in range(12):
        middle = 4 if index < 5 else 5 if index <= 6 else 6
        right = 11 - middle - 1
        assert 11 + 1 - (middle + 1) == right + 1
        insertion = index if index <= 5 else index - middle - 1
        assert 0 <= insertion <= (middle if index <= 5 else right) < 11
    print("12 split positions checked")


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Require Python assertions")
    with tempfile.TemporaryDirectory() as work:
        tmp = Path(work)
        assert trace(build(tmp, 0)) == trace(build(tmp, 1))
        additional((tmp/"old1.ll").read_text())
        check_bounds()
