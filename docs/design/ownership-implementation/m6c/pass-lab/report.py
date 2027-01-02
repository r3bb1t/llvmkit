"""Render the study without network access. The ZIP is stable for identical inputs."""
import sys,json,shutil,hashlib,zipfile,os
from pathlib import Path
from statistics import median
def data():
    root=Path('evidence')
    src=json.loads((root/'summary.json').read_text())
    out=[]
    for r in src:
        obj={k:r[k] for k in ['trial','key','n','r','pairs','left','right']}
        for k in ('wall','cpu','life'):
            m=r[k]
            obj[k]=[m['a'][1],m['b'][1],m['ratio'][1],*m['ci'],m['a'][2],m['b'][2]]
        obj['phase']=[[v[0] for v in x]for x in r['phases']]
        obj['sessions']=r['wall']['sessions']
        out.append(obj)
    assert len(out)==481 and sum(o['pairs'] for o in out)==26688
    memory={}
    for f in ('mem','extra'):
        for line in (root/(f+'.jsonl')).read_text().splitlines():
            w,k,n,r,a,z=json.loads(line)
            t=memory.setdefault(k,dict(n=n,r=r))
            t.setdefault(w,[]).append(([a[0],a[3],a[3]-a[4]] if a else [None]*3)+[z[2][2]])
    for t in memory.values():
        for w in ['kit','all','ref']:
            t[w]=[median(vals) if vals[0]!=None else None for vals in zip(*t[w])]
    instr={}
    for f in ('events','trace'):
        for line in (root/(f+'.jsonl')).read_text().splitlines():
            w,k,n,r,v=json.loads(line)
            instr.setdefault(k,dict(n=n,r=r))[w.split('-')[0]]=v['Ir']
    return dict(rows=out,memory=memory,events=instr,noise=json.loads((root/'steal.json').read_text()))
def generate():
    doc=Path('review.template').read_text().replace('@@JS@@',Path('review.js').read_text()).replace('@@DATA@@',json.dumps(data(),separators=(',',':')))
    assert 'src="http' not in doc and 'href="http' not in doc
    Path('index.html').write_text(doc)
def check():
    from playwright.sync_api import sync_playwright
    with sync_playwright() as pw:
        browser=pw.chromium.launch(executable_path=shutil.which("chromium"),args=['--disable-dev-shm-usage'])
        for width in [320,390,1280]:
            page=browser.new_page(viewport=dict(width=width,height=886),offline=True)
            errors=[];page.on('pageerror',lambda e: errors.append(str(e)))
            page.set_content(Path('index.html').read_text())
            assert not errors,errors
            if len(sys.argv)>2:page.screenshot(path=str(Path(sys.argv[2])/f"visual-{width}.png"))
            results=page.evaluate("""() => {
                let visited=0
                const fit=()=>{if(document.body.scrollWidth>innerWidth)throw Error('overflow '+innerWidth+' '+document.body.scrollWidth)}
                fit()
                for(const sel of ['trend','memory','event','clock','group','trial']){
                    const s=document.getElementById(sel)
                    for(const op of s.options){
                       s.value=op.value;s.dispatchEvent(new Event('change'))
                       if(sel=='trial' && op.value)visited+=document.querySelectorAll('.cell').length
                       fit()
                    }
                    s.selectedIndex=0;s.dispatchEvent(new Event('change'))
                }
                document.querySelector('#reset').click()
                if(document.querySelectorAll('.cell').length!==481) throw Error('missing cells')
                const q=document.querySelector('#query')
                q.value='pipe_many';q.dispatchEvent(new Event('input'))
                document.querySelector('details').open=true;fit()
                return visited
            }""")
            assert results==481 and not errors,(results,errors)
            print(width,results,'cells visited without overflow')
            page.close()
        page=browser.new_page(offline=True)
        page.set_content(Path('brief.template').read_text())
        page.pdf(path='summary.pdf',print_background=True,prefer_css_page_size=True)
        browser.close()
def archive():
    folder=Path(os.environ.get('DEST','.'))
    for full in [False,True]:
        base=folder/('pass-review.zip' if full else 'offline.zip')
        with zipfile.ZipFile(base,'w',compression=zipfile.ZIP_DEFLATED,compresslevel=9) as z:
            def add(name,data):
                info=zipfile.ZipInfo('pass-lab/'+name,(2026,1,1,0,0,0))
                info.compress_type=zipfile.ZIP_DEFLATED
                z.writestr(info,data)
            sha=[]
            for f in sorted(Path('.').rglob('*')):
                if not f.is_file() or f.suffix=='.zip' or '__pycache__' in str(f) or f.name.startswith('.'):continue
                if not full and str(f) not in ('index.html','summary.pdf','RESULTS.md'):continue
                data=f.read_bytes()
                sha.append(hashlib.sha256(data).hexdigest()+'  '+str(f))
                add(str(f),data)
            add('SHA256SUMS', ('\n'.join(sha)+'\n').encode())
        with zipfile.ZipFile(base) as z:
            assert not z.testzip()
            print(base.name,len(z.namelist()),base.stat().st_size,hashlib.sha256(base.read_bytes()).hexdigest())
if __name__=='__main__':globals()[sys.argv[1]]()
