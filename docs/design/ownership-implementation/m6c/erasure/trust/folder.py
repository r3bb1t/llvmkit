"""Rust-only negative controls over the pinned inverse. Run in trust/."""
import subprocess as sp
from pathlib import Path
import tempfile

lib = Path("folder.rs").read_text()
client = Path("client.rs").read_text()
tests = [
    ("sealed built-in", "struct Inverse;",
     """struct Inverse;
impl Builtin for Inverse {
    fn fold<'q>(&self,_q:Request<'q>)->Option<Substitution<'q>> {None}
}""","E0277"),
    ("substitution as rule", "q.cancel_zext()", "Some(q.substitute(q.argument(Param::Y)))","E0308"),
    ("forge recognized result", "q.cancel_zext()", "Some(Recognized(q.argument(Param::Y)))","E0423"),
    ("carry candidate across requests","q.cancel_zext()",
     "inspect(|other| { let _ = q.check_inverse(other.argument(Param::X)); }); q.cancel_zext()","E0521"),
    ("carry recognized answer across requests","q.cancel_zext()",
     "inspect(|other| other.cancel_zext())","lifetime may not live long enough"),
    ("carry open answer across requests","Some(q.substitute(q.argument(self.0)))",
     "inspect(|other| Some(other.substitute(other.argument(self.0))))","lifetime may not live long enough"),
]

with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp)
    libfile = path/"folder.rs"
    caller = path/"client.rs"
    exe = path/"client"
    rust = ["rustc","+1.96.0","--edition=2024"]
    library = [*rust,"-Dwarnings","--crate-type=lib",libfile,"-o",path/"libfolder.rlib"]
    downstream = [*rust,caller,"--extern","folder="+str(path/"libfolder.rlib"),"-o",exe]
    libfile.write_text(lib)
    caller.write_text(client)
    sp.run(library,check=True)
    sp.run([*downstream,"-Dwarnings"],check=True)
    sp.run([exe],check=True)
    print("both built-ins, recipe, checked proposal and custom choices passed")
    for title,before,after,diagnostic in tests:
        assert client.count(before)==1
        caller.write_text(client.replace(before,after))
        p = sp.run([*downstream,"--emit=metadata"],capture_output=True,text=True)
        assert p.returncode and diagnostic in p.stderr,(title,p.stderr[:1000])
        print("rejected",title,diagnostic)
    # Mutate the root of trust. Both the recipe and its checker now agree on Y.
    bad = lib.replace("Input::ZExt(actual) => Some(Recognized(self.argument(actual)))",
                      "Input::ZExt(_actual) => Some(Recognized(self.argument(Param::Y)))")
    assert lib!=bad
    libfile.write_text(bad)
    sp.run(library,check=True)
    caller.write_text(client)
    sp.run([*downstream,"-Dwarnings"],check=True)
    p = sp.run([exe],capture_output=True,text=True)
    assert p.returncode and "left: Existing(Y)" in p.stderr and "right: Existing(X)" in p.stderr,p.stderr
    caller.write_text("""use folder::*;
fn main(){
   inspect(|q|assert!(q.check_inverse(q.argument(Param::Y)).is_ok()));
}""")
    sp.run([*downstream,"-Dwarnings"],check=True)
    sp.run([exe],check=True)
    print("corrupt recognizer compiled and passed shared check, independent caller caught it")
