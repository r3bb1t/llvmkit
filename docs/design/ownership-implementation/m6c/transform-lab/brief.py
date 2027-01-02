"""Handheld PDF with charts built from the same raw results as the interactive review."""
from pathlib import Path
import json,shutil,html
from playwright.sync_api import sync_playwright
rows=json.loads(Path('evidence/summary.json').read_text())
def pick(t,k,n=2048,r=1):
    return next(v['wall'] for v in rows if (v['trial'],v['key'],v['n'],v['r'])==(t,k,n,r))
def bar(k,label):
    m=pick('finalfixed','run_'+k)
    val=m['ratio'][1];lo,hi=m['ci']
    return f'<div class="row"><b>{label}</b><span>{val:.2f}× &nbsp; [{lo:.2f}, {hi:.2f}]</span><div class="track"><div style="width:{val*100}%"></div></div></div>'
chart=''.join(bar(k,label)for k,label in [('many','Named functions'),('mixed','Mixed functions'),('flow','Repeated analysis'),('join','Parallel edges and PHIs'),('chain','Arithmetic and DCE'),('calls','Annotated calls'),('cold','Unchanged code'),('fan','High fan-out')])
snippet=Path('client.rs').read_text().split('pub fn combine')[0].split('use transformlab::*;')[1].strip()
template="""<!doctype html><meta charset="utf-8"><style>
@page{size:480px 860px;margin:0}*{box-sizing:border-box}body{margin:0;color:#15323a;font:15px/1.39 system-ui}
article{width:480px;height:860px;padding:31px 32px;background:#f6f7f1;break-after:page;position:relative}
article:last-child{break-after:auto}small,b,strong{font-weight:730}small{color:#006e63;text-transform:uppercase;letter-spacing:.08em}
h1{font-size:35px;line-height:1.04;letter-spacing:-.04em;margin:19px 0 16px}h2{font-size:20px;line-height:1.22;margin:17px 0 7px}p{margin:7px 0 12px}
footer{position:absolute;bottom:23px;border-top:1px solid #becfc8;padding-top:8px;font-size:12px;width:416px;color:#425960}
aside{padding:14px 16px;background:#dceee7;border-radius:12px;margin:15px 0}aside.bad{background:#ffe5d4}
.row{margin:9px 0;font-size:14px}.row span{float:right;font-variant-numeric:tabular-nums}.track{height:8px;background:#d9e3df;clear:both;border-right:2px solid #132d36;margin-top:3px}.track div{height:100%;background:#057769}
.note{font-size:13px;color:#405b62}pre{padding:15px;border-radius:11px;background:#122d36;color:#edfff8;font:12.5px/1.48 monospace}
</style>
<article><main><small>LLVMKit &nbsp; / &nbsp; Transformations &nbsp; · &nbsp; 1 of 3</small>
<h1>How fast could<br>passes run?</h1>
<aside class="bad"><b>Production took 119× LLVM’s pass time at 64 functions.</b> The earlier copy reduced this to 4.18× at 64. It still took 5.66× at 1,024 functions after avoiding repeated full verification on the fixture.</aside>
<h2>A different test of physical storage</h2>
<p>The compact, fixed-page model and C++ on LLVM ran the same restricted transformations. Shorter bars are better. The right edge is LLVM at 1×.</p>
@chart@
<p class="note">2,048 units, one round. The unit is a function for the first, second and fourth rows and a step within one function otherwise. Median paired wall-time ratios with 95% intervals. No general optimizer speedup is implied.</p>
</main><footer>Research only &nbsp; · &nbsp; LLVM 22.1.4 &nbsp; / &nbsp; Rust 1.96 &nbsp; · &nbsp; D1–D18 unchanged</footer></article>
<article><main><small>LLVMKit &nbsp; / &nbsp; Transformations &nbsp; · &nbsp; 2 of 3</small>
<h1>What the compiler<br>can guarantee</h1>
<p>In a verified, eligible region, the ordinary Rust loop really compiles.</p>
<pre>@snippet@</pre>
<h2>One location at a time</h2>
<p>The editor advances before yielding the add. Its operands can be used at that site. Replacement consumes the site and retires its exact identity. Rust rejects a second replacement and carrying an old operand to the next site.</p>
<aside><b>Check the exception.</b> A verified add in unreachable LLVM IR can use itself. A general editor must distinguish exceptional sites before offering direct substitution.</aside>
<h2>Correct type, wrong answer</h2>
<p>For (9 + 0) + 4, choosing the zero instead of the left operand returned 4 instead of 13. Both forms passed independent verification. The transformation author still owes the semantic proof.</p>
</main><footer>Compiled in client.rs &nbsp; · &nbsp; Negative execution test in wrong.rs</footer></article>
<article><main><small>LLVMKit &nbsp; / &nbsp; Transformations &nbsp; · &nbsp; 3 of 3</small>
<h1>What to take forward</h1>
<h2>Keep one graph and typed views</h2>
<p>Use 48-byte common rows, ordered bidirectional uses and a live incarnation for persistent IDs. Flat storage won most editing trials. Fixed-size pages bounded growth and won the unchanged scan.</p>
<h2>Spend work only on changed facts</h2>
<p>On one dependency analysis, invalidating after each rewrite cost 427× as much when the next rewrite queried it. Reading once after a batch left no clear advantage. The proof does not transfer to unrelated analyses.</p>
<h2>Measure the whole system</h2>
<p>At 512 functions, saving one allocation per function removed 512 of 43,508 allocations from the earlier copy. The combined timing interval still included no change. At eight rounds the fixed-page chain also had no clear lead over LLVM.</p>
<aside><b>Before migration</b><br>Cover every affected verifier rule and exceptional user. Prove total publication or consume the editor around interruptible work. Preserve independent verification and repeat the comparison on general pipelines.</aside>
<p class="note">@pairs@ randomized pairs, two placements, six process pairs per trial. Median guest steal was 29.0%. Full timings and exclusions accompany the interactive report.</p>
</main><footer>Read CONTRACT.md, INVARIANTS.md and RESULTS.md in the archive.</footer></article>"""
doc=template.replace('@chart@',chart).replace('@snippet@',html.escape(snippet)).replace('@pairs@',f"{sum(q['pairs'] for q in rows):,}")
with sync_playwright() as p:
    browser=p.chromium.launch(executable_path=shutil.which("chromium"),args=['--disable-dev-shm-usage'])
    page=browser.new_page(viewport=dict(width=480,height=860),offline=True)
    page.set_content(doc)
    page.emulate_media(media='print')
    gaps=page.evaluate("Array.from(document.querySelectorAll('article'),a=>a.querySelector('footer').getBoundingClientRect().top-a.querySelector('main').getBoundingClientRect().bottom)")
    print('footer clearance',gaps)
    assert min(gaps)>3
    page.pdf(path='brief.pdf',prefer_css_page_size=True,print_background=True)
    page.screenshot(path='summary.png')
    browser.close()
