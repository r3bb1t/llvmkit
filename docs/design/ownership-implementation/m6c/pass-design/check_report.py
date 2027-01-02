"""Render the embedded document entirely offline. Chromium, no server or requests."""
from pathlib import Path
import os,json,shutil
from playwright.sync_api import sync_playwright
U=Path(os.environ['U'])
html=Path("index.html").read_text()
with sync_playwright() as p:
    browser=p.chromium.launch(executable_path=shutil.which("chromium"),args=['--disable-dev-shm-usage'])
    for width in (320,390,1280):
        page=browser.new_page(viewport=dict(width=width,height=1000),offline=True)
        errors=[]
        page.on('pageerror',lambda e:errors.append(str(e)))
        page.on('request',lambda r:errors.append(r.url))
        page.set_content(html)
        assert page.locator('#visits').inner_text()=='8,128'
        if width==390:
            page.locator('#walks').screenshot(path=U/'portrait.png')
        page.locator('#sizes button').first.click()
        assert page.locator('#visits').inner_text()=='28'
        page.locator('#choices button').nth(1).click()
        assert 'reference' in page.locator('#effects').inner_text()
        page.locator('#patterns button').first.click()
        assert '1 / 4,096' in page.locator('#flow').inner_text()
        count=page.evaluate("""()=>{
          function fits(){if(document.documentElement.scrollWidth>innerWidth) throw Error('overflow')}
          let n=0;fits()
          for (const b of document.querySelectorAll('button')){b.click();fits()}
          for(const trial of $('trial').options){
            $('trial').value=trial.value;loadCells();
            for(const item of $('case').options){
              $('case').value=item.value;
              for(const m of $('metric').options){
                $('metric').value=m.value; show();
                if(/NaN|undefined/.test($('result').innerText))throw Error('missing');
                fits();n++;
              }
            }
          }
          return n
        }""")
        assert count==4*len(json.loads(Path('evidence/summary.json').read_text()))
        assert not errors,errors
        print(width,count,'metric views, no page overflow, no requests or script errors')
        page.close()
    browser.close()
