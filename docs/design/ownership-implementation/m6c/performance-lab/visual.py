"""Embed all measurements. Render an offline companion PDF and archive after review."""
import json,shutil,hashlib,zipfile,sys
from pathlib import Path
from playwright.sync_api import sync_playwright
def generate():
    data=lambda name:json.loads(Path('evidence/'+name+'.json').read_text())
    rows=data('summary')
    cg=[json.loads(line) for line in Path('evidence/phase-counts.jsonl').read_text().splitlines()]
    d=next(x for x in map(json.loads,open('evidence/profiles.jsonl')) if x['tool']=='rust-val' and x['n']==4096 and x['shape']=='high')
    heap={k:b[1]/4096 for k,b in sorted(d['heap'].items(),key=lambda item:-item[1][1])}
    facts=dict(rows=rows,noise=data('noise')['cases'],growth=data('growth'),counts=cg,heap=heap)
    assert len(rows)==len(facts['noise'])
    doc=Path("review.template").read_text().replace('@@JS@@',Path('review.js').read_text()).replace('@@JSON@@',json.dumps(facts,separators=(',',':')))
    assert 'src="http' not in doc and 'href="http' not in doc
    Path('index.html').write_text(doc)
def check():
    with sync_playwright() as pw:
        browser=pw.chromium.launch(executable_path=shutil.which("chromium"),args=['--disable-dev-shm-usage'])
        for width in [340,390,1440]:
            page=browser.new_page(viewport=dict(width=width,height=920),offline=True)
            errors=[]
            page.on("pageerror",lambda e: errors.append(str(e)))
            page.set_content(Path("index.html").read_text())
            assert not errors,errors
            assert page.locator('#tiles strong').count()==3
            assert page.locator('svg').count()==4
            if len(sys.argv)>2:page.screenshot(path=str(Path(sys.argv[2])/f"charts-{width}.png"))
            results=page.evaluate("""() => {
                let visited=0
                const fit=()=>{if(document.body.scrollWidth>innerWidth)throw Error('overflow '+val('trial'))}
                const keys=id=>Array.from(el(id).options,o=>o.value)
                for(let t of keys('trial')){
                    el('trial').value=t; choose()
                    for(let p of keys('profile')){
                        el('profile').value=p; choose()
                        for(let i of keys('pair')){
                            el('pair').value=i; choose()
                            for(let c of keys('work')){
                                el('work').value=c; choose()
                                for(let n of keys('size')){
                                    el('size').value=n
                                    el('metric').selectedIndex=visited%4
                                    choose()
                                    if(el('tiles').textContent.includes('NaN')||!el('raw').textContent.includes('csv.gz'))throw Error(c)
                                    visited++
                                }
                            }
                            fit()
                        }
                    }
                }
                for(let m of keys('memcase')){el('memcase').value=m;mem();fit()}
                for(let s of keys('sharing')){el('sharing').value=s;el('range').value='128';pulse();fit()}
                for(let s of keys('cg')){el('cg').value=s;cost();fit()}
                return [visited,rows.length]
            }""")
            assert results[0]==results[1],results
            assert not errors,errors
            print(width,results,'configurations, clock selection, offline charts and overflow OK')
            page.close()
        if Path('summary.template').exists():
            page=browser.new_page(offline=True)
            page.set_content(Path('summary.template').read_text())
            page.pdf(path="summary.pdf",print_background=True,prefer_css_page_size=True)
        browser.close()
def archive():
    folder=Path('.')
    files=[p for p in folder.rglob('*') if p.is_file() and p.suffix!='.zip' and not set(p.parts)&{'target','.git','__pycache__'}]
    manifest=[]
    with zipfile.ZipFile('performance.zip','w',compression=zipfile.ZIP_DEFLATED,compresslevel=8) as z:
        def add(name,data):
            info=zipfile.ZipInfo(name,(2026,1,1,0,0,0))
            z.writestr(info,data,compress_type=zipfile.ZIP_DEFLATED,compresslevel=8)
        for p in sorted(files):
            b=p.read_bytes()
            manifest.append(hashlib.sha256(b).hexdigest()+'  '+str(p))
            add(str(p),b)
        add("SHA256SUMS",('\n'.join(manifest)+'\n').encode())
    with zipfile.ZipFile("performance.zip") as z:
        assert not z.testzip() and {'index.html','summary.pdf','RESULTS.md'}<=set(z.namelist())
        print(len(z.namelist()),'files OK')
if __name__=='__main__':globals()[sys.argv[1]]()
