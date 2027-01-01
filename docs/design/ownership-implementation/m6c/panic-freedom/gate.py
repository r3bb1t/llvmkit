"""Version-specific LLVM call-graph triage. No result here certifies an entire program."""
from collections import defaultdict, deque
import os
from pathlib import Path
import re
import subprocess as sp
import tempfile
from origins import HERE, BASE, RUST
from trial import MODES

OPT = os.getenv("LLVM_OPT", "opt")
# Accept only identified target intrinsics when checking optimized issuer roots.
BENIGN = ("llvm.scmp.", "llvm.ucmp.", "llvm.ctpop.", "llvm.lifetime.", "llvm.fshl.", "llvm.memcpy.", "llvm.memset.", "llvm.assume",
          "llvm.memmove.", "llvm.experimental.noalias.scope.decl", "llvm.uadd.with.overflow.",
          "llvm.uadd.sat.", "llvm.sadd.with.overflow.", "llvm.umin.", "llvm.umax.")
HAZARD = re.compile("panic|unwrap_failed|expect_failed|assert_failed|fail|abort|trap|capacity_overflow|raw_vec::handle_error")
ALLOC = ("__rustc::__rust_alloc", "__rustc::__rust_no_alloc_shim_is_unstable_v2",
         "alloc::alloc::handle_alloc_error", "__rustc::__rust_alloc_zeroed", "__rustc::__rust_dealloc")


class Graph:
    def __init__(self, path):
        text = path.read_text()
        # The demangled name is a reporting aid only. Use symbols for edges.
        self.names = {}
        self.defined = set()
        for title, kind, symbol in re.findall(
                r"^; ([^\n]+)\n(?:; Function Attrs:[^\n]+\n)?(define|declare) [^\n@]*@\"?([^\"(]+)\"?\(", text, re.M):
            if not title.startswith("Function Attrs:"):
                self.names[symbol] = title
        self.defined.update(re.findall(r'^define [^\n@]*@"?([^"(]+)"?\(', text, re.M))
        p = sp.run([OPT, "-passes=verify,print-callgraph", "-disable-output", path],
                   capture_output=True, text=True, check=True)
        self.edges = defaultdict(set)
        self.indirect = set()
        src = None
        for line in p.stderr.splitlines():
            if line.startswith("Call graph node"):
                src = None if "null function" in line else line.split("'")[1]
            elif src and "calls function" in line:
                self.edges[src].add(line.split("'")[1])
            elif src and "calls external node" in line:
                if src in self.defined:
                    self.indirect.add(src)
            elif src and line.strip():
                raise RuntimeError(line)
        assert self.edges

    def trace(self, root, verbose=False):
        roots = [s for s in self.defined if self.names.get(s) == root]
        assert len(roots) == 1, (root, roots)
        q = deque([(roots[0], [])])
        seen = set()
        findings = defaultdict(list)
        while q:
            s, path = q.popleft()
            if s in seen:
                continue
            seen.add(s)
            name = self.names.get(s,s)
            path = path + [name]
            if s in self.indirect:
                findings["indirect"].append(path)
            if HAZARD.search(name):
                findings["hazard"].append(path)
            elif name in ALLOC:
                findings["allocator"].append(path)
            elif s not in self.defined and not s.startswith(BENIGN):
                findings["external"].append(path)
            q.extend((target,path) for target in sorted(self.edges[s]))
        print(root, "nodes",len(seen), {k:len(v) for k,v in sorted(findings.items())})
        for category, paths in sorted(findings.items()):
            for p in paths:
                if verbose or category != "allocator":
                    print(" ",category, " -> ".join(p if verbose else p[-1:]))
        return findings


def build(src, flags, tmp):
    out = tmp/(src.stem+".ll")
    sp.run([*RUST, *flags, "-Coverflow-checks=yes", "--crate-type=lib",
            "--emit=llvm-ir", src, "-o", out], check=True)
    return Graph(out)


def check(tmp, mode, flags):
    print(mode, flush=True)
    opt = mode == "release"
    g = build(HERE/"closed.rs",flags,tmp)
    for symbol in ("publish", "Block::int_add", "Block::ret", "release"):
        paths = g.trace("closed::"+symbol, bool(os.getenv("VERBOSE")))
        assert not (set(paths)-{"allocator", "hazard"}), paths
        allowed = {"core::panicking::panic_in_cleanup"} if symbol == "release" else set()
        if mode == "debug":
            allowed.update("core::panicking::panic_"+s for s in (
                "in_cleanup", "null_pointer_dereference", "misaligned_pointer_dereference", "nounwind_fmt"))
        hazards = {p[-1] for p in paths.get("hazard",())}
        assert hazards == allowed, (symbol, hazards, allowed)
        if mode != "debug" and symbol != "release":
            assert all(p[-1] != "__rustc::__rust_dealloc" for p in paths.get("allocator",()))
            if symbol == "publish":
                assert not paths
    if mode == "workspace":
        return
    g = build(HERE/"controls.rs",flags,tmp)
    for symbol in ("indirect_index","overflow","divide","reborrow","destructor",
                   "contradicted","hidden","conversion","deliberate","capacity",
                   "callback","push","admitted","assertion","proven"):
        paths = g.trace("controls::"+symbol, symbol=="indirect_index")
        if symbol == "callback":
            assert paths["indirect"]
        elif symbol in ("admitted","proven","assertion") and opt:
            assert not paths
        elif symbol in ("capacity","push"):
            assert paths["hazard"] or paths["external"]
        elif symbol not in ("admitted","proven"):
            assert paths["hazard"], symbol
    if opt:
        assert build(HERE/"owned_links.rs", flags,tmp).trace("owned_links::publish")["hazard"]
        old_graph = build(BASE,flags,tmp)
        old_paths = old_graph.trace("kernel::Body::publish",True)
        assert not (set(old_paths)-{"allocator","hazard"})
        assert {p[-1] for p in old_paths["hazard"]} == {
            "core::panicking::panic", "core::panicking::panic_in_cleanup",
            "core::option::unwrap_failed", "core::slice::index::slice_index_fail",
            "llvm.trap", "core::panicking::panic_fmt"}
        # Mutation control for allocation ordering.
        src = (HERE/"closed.rs").read_text()
        old = 'Box::write(\n            Box::<Row>::new_uninit(),'
        assert src.count(old)==1
        variant = tmp/"eager.rs"
        variant.write_text(src.replace(old,'Box::new('))
        assert build(variant,flags,tmp).trace("eager::Block::int_add")["hazard"]


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Require Python assertions")
    assert "LLVM version 22.1.4" in sp.check_output([OPT,"--version"],text=True)
    with tempfile.TemporaryDirectory() as work:
        for name, options in {**MODES,"workspace":["-Copt-level=1","-Cdebug-assertions=no"]}.items():
            check(Path(work),name,options)
