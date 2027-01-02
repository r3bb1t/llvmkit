"""One portable HTML document. Validate against real browser layouts with networking disabled."""
import sys,json,shutil,zipfile,hashlib
from pathlib import Path
from playwright.sync_api import sync_playwright
def generate():
    data={name:json.loads(Path('evidence/'+name+'.json').read_text()) for name in ['summary','costs','noise']}
    data['rows']=data.pop('summary')
    doc=Path('review.template').read_text().replace('@@JS@@',Path('review.js').read_text()).replace('@@JSON@@',json.dumps(data,separators=(',',':')))
    assert 'src="http' not in doc and 'href="http' not in doc
    Path('index.html').write_text(doc)
def check():
    with sync_playwright() as pw:
        browser=pw.chromium.launch(executable_path=shutil.which("chromium"),args=['--disable-dev-shm-usage'])
        for width in [320,390,1280]:
            page=browser.new_page(viewport=dict(width=width,height=890),offline=True)
            errors=[];page.on('pageerror',lambda e: errors.append(str(e)))
            page.set_content(Path("index.html").read_text())
            assert not errors,errors
            assert page.locator('#list .item').count()==len(json.loads(Path('evidence/summary.json').read_text()))
            assert page.locator('#ladder .row').count()==7
            if len(sys.argv)>2:page.screenshot(path=str(Path(sys.argv[2])/f"charts-{width}.png"))
            results=page.evaluate("""() => {
                let visited=0
                const fit=()=>{if(document.body.scrollWidth>innerWidth)throw Error('overflow '+innerWidth+' '+document.body.scrollWidth)}
                fit()
                for(let id of ['op','unit','cost','amount','event','capacity','trial','case','profile','metric','impl']){
                    const s=el(id),save=s.value
                    for(let opt of s.options){
                       if (innerWidth==390||!['case','impl'].includes(id)||opt.index<3){
                           s.value=opt.value;s.dispatchEvent(new Event('change',{bubbles:true}))
                           if(!el('list').querySelector('details'))throw Error(id+' no results')
                           el('list').querySelector('details').open=true;fit();visited++
                       }
                    }
                    s.value=save;s.dispatchEvent(new Event('change',{bubbles:true}))
                }
                el('reset').click();return visited
            }""")
            assert not errors,errors
            print(width,results,'selections checked')
            page.close()
        if Path('brief.template').exists():
            page=browser.new_page(offline=True)
            page.set_content(Path('brief.template').read_text())
            page.pdf(path='summary.pdf',print_background=True,prefer_css_page_size=True)
        browser.close()
def archive():
    base=Path('dense-review.zip')
    with zipfile.ZipFile(base,'w',compression=zipfile.ZIP_DEFLATED,compresslevel=9) as z:
        def add(name,data):
            info=zipfile.ZipInfo('dense-lab/'+name,(2026,1,1,0,0,0))
            info.compress_type=zipfile.ZIP_DEFLATED
            z.writestr(info,data)
        sha=[]
        for f in sorted(Path('.').rglob('*')):
            if f.is_file() and f!=base and '__pycache__' not in str(f) and not f.name.startswith('.'):
                data=f.read_bytes()
                sha.append(hashlib.sha256(data).hexdigest()+'  '+str(f))
                add(str(f),data)
        add('SHA256SUMS',('\n'.join(sha)+'\n').encode())
    with zipfile.ZipFile(base) as z:
        assert not z.testzip()
        print(len(z.namelist()),base.stat().st_size,hashlib.sha256(base.read_bytes()).hexdigest())
if __name__=='__main__':globals()[sys.argv[1]]()
