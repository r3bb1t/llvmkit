"""Optional offline reader. Run python3 handout.py /path/to/review.html.
Needs Pandoc with GFM, Pygments and the research lab's dependencies.
It runs the Rust example drivers. It never executes generated LLVM IR.
"""
from html import escape
from pathlib import Path
import re
import subprocess as sp
import sys
from urllib.parse import urljoin

from pygments import highlight
from pygments.formatters import HtmlFormatter
from pygments.lexers import get_lexer_by_name

HERE = Path(__file__).resolve().parent
LAB = HERE / "lab"
FORMATTER = HtmlFormatter(nowrap=True)
EXAMPLES = [
    ("signatures", "Integer, floating and void returns", "Choose the signature in each arm of the loop.", "3"),
    ("memory", "Load, add and store", "Follow the offset field from the stack to an atomic operation."),
    ("arithmetic", "Expressions and folding", "Find the value 42 and the inserted named sum."),
    ("flow", "PHIs, switches and calls", "Compare the switch and conditional branch. The right input arrives last."),
    ("width", "A runtime integer width", "Compare the direct and scoped uses of one arithmetic helper."),
    ("application", "An application-owned algorithm", "Use the same program with native arithmetic and an IR writer.", "2"),
    ("completion", "One helper, different parents", "The caller chooses a straight body or a conditional.", "2"),
    ("record", "Typed internal records", "This narrower writer derives each result from its role."),
]


def command(*cmd, **kwargs):
    return sp.check_output(cmd, text=True, cwd=HERE, **kwargs).strip()


def code(language, source):
    marked = highlight(source, get_lexer_by_name(language), FORMATTER)
    return '<pre class="syntax"><code>' + marked + '</code></pre>'


def examples():
    out = []
    for name, title, intro, *args in EXAMPLES:
        source = (LAB / "examples" / (name + ".rs")).read_text()
        ir = command("cargo", "+1.96.0", "run", "--quiet", "--locked",
                     "--manifest-path", str(LAB / "Cargo.toml"), "--example", name, "--", *args)
        assert ir.startswith("; case "), name
        extra = ""
        if name == "record":
            issuer = (LAB / "examples/typed/mod.rs").read_text()
            extra = '<h3>typed/mod.rs</h3>' + code("rust", issuer)
        expanded = " open" if name == "signatures" else ""
        out.append(f'''<details{expanded}><summary>{escape(title)}</summary>
<p>{escape(intro)}</p><div class="compare">
<div><h3>Rust · {name}.rs</h3>{code("rust", source)}{extra}</div>
<div><h3>Emitted LLVM IR</h3>{code("llvm", ir)}</div></div></details>''')
    return "".join(out)


def article(page, base):
    source = (HERE / page).read_text()
    def link(match):
        target = match.group(1)
        if target.startswith(("#", "https://")):
            return match.group(0)
        if target == "review.html":
            return "](#callers)"
        url = urljoin(base, target)
        if (HERE / target).is_dir():
            url = url.replace("/blob/", "/tree/")
        return "](" + url + ")"
    source = re.sub(r"\]\(([^)]+)\)", link, source)
    html = command("pandoc", "-f", "gfm", "-t", "html5", "--wrap=none", "--no-highlight", input=source)
    html = html.replace("<table>", '<div class="scroll"><table>').replace("</table>", "</table></div>")
    return '<article>' + html + '</article>'


STYLE = """
*{box-sizing:border-box}html{scroll-padding-top:5rem}
body{margin:0;background:#f7f8f6;color:#182e34;font:17px/1.58 system-ui,sans-serif}
main,nav,header{padding-inline:clamp(16px,5vw,82px);margin:auto;max-width:1560px}
header{padding-block:46px 31px}header h1{font-size:clamp(2rem,5vw,4.3rem);line-height:1.09;letter-spacing:-.05em;margin:16px 0}
header p{font-size:1.13rem;margin:0 0 16px}small,h3{font:700 13px/1.55 system-ui;letter-spacing:.05em;color:#036950}
nav{position:sticky;top:0;background:#123239;display:flex;gap:28px;overflow:auto;z-index:1;white-space:nowrap}
nav a{color:white;padding:13px 0;text-decoration:none;font-weight:550;font-size:.94rem}
main{padding-bottom:80px}section{padding-block:20px;border-bottom:1px solid #cfdad6}
article{max-width:1090px;margin:auto}h1,h2{line-height:1.23;letter-spacing:-.025em}
h1{font-size:2rem}h2{margin-top:2em;font-size:1.53rem}h3{margin-top:24px;font-size:15px}
p,li{max-width:81ch}li{padding-bottom:.35rem}a{color:#075e70;text-underline-offset:3px}
a:hover,summary:hover{text-decoration:underline}summary{font-weight:650;cursor:pointer;color:#064e51}
details{background:white;border:1px solid #d4deda;padding:16px 22px;margin:11px 0;border-radius:10px}
.compare{display:grid;grid-template-columns:1.05fr 1fr;gap:20px}.compare>div{min-width:0}
code{font: .88em ui-monospace,Consolas,monospace;overflow-wrap:anywhere;color:#1e4f55}
pre{overflow:auto;border-left:3px solid #19a27b;background:#ecf2f1;padding:17px}
pre code{font:14px/1.55 ui-monospace,Consolas,monospace;overflow-wrap:normal;color:#14303f}
pre.syntax{margin-top:0;max-height:72vh;background:#f5f8fa}
blockquote{margin:12px 0;padding:4px 18px;background:#fff3d9;border-left:4px solid #f3a529}
.scroll{overflow:auto}table{border-collapse:collapse;background:white;font-size:.91rem;width:100%;min-width:640px}
td,th{padding:11px;text-align:left;vertical-align:top;border-bottom:1px solid #d7e3df}
th{color:white;background:#163e46}tbody tr:nth-child(even){background:#f1f4f2}
@media(max-width:900px){.compare{grid-template-columns:1fr}details{padding:13px}body{font-size:16px}}
@media print{nav{display:none}pre{white-space:pre-wrap;overflow-wrap:anywhere}pre.syntax{max-height:none}
.compare{display:block}table{min-width:0}tr{break-inside:avoid}}
"""


def main(destination):
    revision = command("git", "rev-parse", "HEAD")
    path = command("git", "rev-parse", "--show-prefix")
    base = f"https://github.com/r3bb1t/llvmkit/blob/{revision}/{path}"
    document = f"""<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>LLVMKit · Instruction emission</title>
<style>{FORMATTER.get_style_defs(".syntax")}{STYLE}</style></head><body>
<header><small>LLVMKIT  /  M6C  /  RESEARCH PREVIEW</small>
<h1>Writing LLVM IR in Rust</h1>
<p>Compare the caller and the emitted instructions. Then review the proposed contracts.</p>
<small>Prototype · {revision[:12]} · Production implementation pending</small></header>
<nav><a href="#callers">Rust &amp; IR</a><a href="#choice">Recommendation</a>
<a href="#api">Instruction reference</a><a href="#editor">Editor</a>
<a href="#evidence">Reproduce</a></nav><main>
<section id="callers"><h1>From Rust calls to IR</h1>
<p>Expand a case to see the external caller and its actual output. Assertions and
injected failures exercise the experiment. The IR is printed for inspection.
It is never executed.</p>{examples()}</section>
<section id="choice">{article("recommendation.md", base)}</section>
<section id="api">{article("reference.md", base)}</section>
<section id="editor">{article("editor.md", base)}</section>
<section id="evidence">{article("README.md", base)}</section></main></body></html>"""
    anchors = re.findall(r' id="([^"]+)"', document)
    assert set(re.findall(r'href="#([^"]+)"', document)) <= set(anchors)
    assert len(anchors) == len(set(anchors))
    assert "<script" not in document and document.count("<summary>") == len(EXAMPLES)
    assert "file://" not in document and "/workspace/" not in document
    destination.write_text(document)


if __name__ == "__main__":
    main(Path(sys.argv[1]))
