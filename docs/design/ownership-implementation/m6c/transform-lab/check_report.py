"""Render the embedded document in offline Chromium. Exercise all case and metric combinations."""
from playwright.sync_api import sync_playwright
from pathlib import Path
import os,json,shutil
X=Path(os.environ['X'])
with sync_playwright() as p:
    browser=p.chromium.launch(executable_path=shutil.which("chromium"),args=['--disable-dev-shm-usage'])
    for width in (320,390,1280):
        page=browser.new_page(viewport=dict(width=width,height=1000),offline=True)
        errors=[]
        page.on('pageerror',lambda e: errors.append(str(e)))
        page.on('request',lambda r: errors.append(r.url))
        page.set_content(Path("index.html").read_text())
        assert not errors,errors
        assert '5.66' in page.inner_text('#old') and '21%' in page.inner_text('#new')
        if width==390: page.screenshot(path=X/'phone.png')
        assert 'while let Some(add)' in page.inner_text('#code1')
        page.locator('#code button').last.click()
        assert 'binary.set_operands' in page.inner_text('#code2')
        if width==390:page.locator('#rust').screenshot(path=X/'roles.png')
        count=page.evaluate("""()=>{
          function fits(){if(document.documentElement.scrollWidth>innerWidth)throw Error('overflow')}
          let n=0;fits()
          for (const b of document.querySelectorAll('button')){b.click();fits()}
          for (const t of $('scale').options){$('scale').value=t.value;$('scale').onchange();fits()}
          for (const t of $('heap').options){$('heap').value=t.value;$('heap').onchange();fits()}
          for (const t of $('trial').options){
            $('trial').value=t.value;load()
            for(const item of $('case').options){
              $('case').value=item.value
              for(const m of $('metric').options){
                $('metric').value=m.value; show()
                if(/NaN|undefined/.test($('raw').innerText))throw Error('missing')
                fits();n++
              }
            }
          }
          return n
        }""")
        assert count==4*len(json.loads(Path('evidence/summary.json').read_text()))
        assert not errors,errors
        print(width,count,'metric and case combinations, offline, zero requests or errors, viewport fits')
        page.close()
    browser.close()
