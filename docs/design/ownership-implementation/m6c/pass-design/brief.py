"""Two fixed, offline pages for readers whose phone does not render HTML attachments."""
import json,shutil
from pathlib import Path
from playwright.sync_api import sync_playwright
rows=json.loads(Path('evidence/summary.json').read_text())
def pick(t,k,n,r=1):
    return next(x['wall'] for x in rows if (x['trial'],x['key'],x['n'],x['r'])==(t,k,n,r))
s=pick('fastref','pipe_many',1024)
html="""<!doctype html><meta charset="UTF-8"><style>
@page{size:480px 814px;margin:0}body{margin:0;color:#122f38;font:15px/1.42 system-ui,sans-serif;font-variant-numeric:tabular-nums}article{padding:27px 28px;width:480px;height:814px;background:#f5f4ed;position:relative;box-sizing:border-box;break-after:page}article:last-child{break-after:auto}
b,small{color:#006550}small,footer{font:bold 11px/1.4 monospace;text-transform:uppercase;letter-spacing:1px}h1{font-size:33px;line-height:1.04;letter-spacing:-1.3px;margin:16px 0}p{margin:10px 0}.card{padding:16px;background:white;border-radius:12px;margin:15px 0}.stat{font-size:28px;line-height:1.3;letter-spacing:-.7px;font-weight:690}.bar{height:13px;border-radius:3px;background:#527184;margin:4px 0 11px}.row{display:flex;justify-content:space-between;font-weight:620}.sub{color:#4d6265;font-size:13px}.note{background:#d6efe6;border-radius:10px;padding:14px}footer{position:absolute;bottom:22px;color:#425c63}hr{border:none;border-top:1px solid #c8d6d3;margin:17px 0}code{font:13px/1.4 monospace}
</style>
<article><main><small>LLVMKit &nbsp; / &nbsp; Pass research &nbsp; · &nbsp; 1 of 2</small>
<h1>Rechecking the world<br>after a local edit</h1>
<p>On 64 small functions, LLVMKit walked the whole module 127 times during simplification and dead-code elimination. A restricted prototype checked each covered edit as it happened.</p>
<div class="card"><small>Intermediate verifier visits to functions</small><div class="stat">8,128 &nbsp;→&nbsp; <b>0</b></div>
<p class="sub">Both admission and an independent final audit remained.</p>
<div class="row"><span>Production</span><span>19.053 ms</span></div><div class="bar"></div>
<div class="row"><span>Experimental copy</span><span>0.685 ms</span></div><div class="bar" style="width:3.6%;background:#008268"></div>
<p class="sub">Paired median time ratio 0.0367 (95% interval 0.0328–0.0436). Includes earlier optimizations. All phases together took 10.8% of production time.</p></div>
<div class="note"><b>LLVM still wins the full pass comparison.</b> At 1,024 functions the follow-up prototype took @ratio@ times LLVM’s pass time. A narrow dataflow analysis did beat LLVM’s equivalent implementation.</div>
<p class="sub">Research only. The supported grammar is limited. An uncovered XOR fold brought back 4,096 visits at 64 functions.</p>
</main><footer>LLVM 22.1.4 · Rust 1.96 · Paired guest measurements</footer></article>
<article><main><small>LLVMKit &nbsp; / &nbsp; Architecture &nbsp; · &nbsp; 2 of 2</small>
<h1>Let the editor carry<br>the proof.</h1>
<p>Pass authors choose what to change. The graph’s writer checks the edit and records which facts changed. Ordinary passes need no manual preservation declarations.</p>
<div class="card"><b>1 &nbsp; Replace a sum with its input</b><p>Check each use, preserve the block graph and retire the old sum. The old ID must never silently point at the input.</p><hr>
<b>2 &nbsp; Delete a block</b><p>Repair incoming values and branches together. Even one global referencing the block can prevent deletion.</p><hr>
<b>3 &nbsp; Ask the next analysis question</b><p>Reuse unaffected facts. Across eight rounds on 64 diamond-shaped functions, retaining block dominance reduced tree builds from 576 to 64 and cut action time by 28% versus forced rebuilding.</p></div>
<div class="note"><b>Keep the independent verifier.</b> Use it for imports, explicit audits, unsupported changes and recovery after coherence is restored. A structurally valid rewrite can still compute the wrong result.</div>
</main><footer>Proposed direction · No production changes</footer></article>""".replace('@ratio@',f"{s['ratio'][1]:.2f}")
with sync_playwright() as p:
    browser=p.chromium.launch(executable_path=shutil.which("chromium"),args=['--disable-dev-shm-usage'])
    page=browser.new_page(viewport=dict(width=480,height=814),offline=True)
    page.set_content(html)
    gaps=page.evaluate("Array.from(document.querySelectorAll('article'),a=>a.querySelector('footer').offsetTop-a.querySelector('main').offsetTop-a.querySelector('main').offsetHeight)")
    print('footer clearance',gaps)
    assert min(gaps)>5
    page.pdf(path='brief.pdf',prefer_css_page_size=True,print_background=True)
    browser.close()
