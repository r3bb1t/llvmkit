"""Local-only review checks. Optional argument saves a printable companion."""
from playwright.sync_api import sync_playwright
from pathlib import Path
import sys,shutil,tempfile
with sync_playwright() as pw:
    browser=pw.chromium.launch(executable_path=shutil.which("chromium"),args=['--disable-dev-shm-usage'])
    for w,h in [(390,840),(1440,940)]:
        page=browser.new_page(viewport=dict(width=w,height=h),offline=True)
        errors=[]
        page.on("pageerror",lambda e: errors.append(str(e)))
        page.set_content(Path('review.html').read_text())
        book=page.locator('#book')
        names=book.locator('option').all_text_contents()
        assert len(names)==12
        for index,name in enumerate(names):
            book.select_option(index=index)
            card=page.locator("article:visible")
            assert card.count()==1 and card.locator(".rust").is_visible()
            assert page.evaluate("document.body.scrollWidth <= innerWidth"),(w,name)
            if index==0 and len(sys.argv)>1:
                page.screenshot(path=str(Path(sys.argv[1]).with_name(f'page{w}.png')))
            if index!=len(names)-1:
                card.locator(".probe").first.click()
            elif w<850:
                page.locator('[data-choice=inspect]').click()
            assert card.locator('.detail:visible').count()==1
            if w<850:assert page.evaluate("document.body.scrollWidth <= innerWidth")
            select=card.locator('.inspect select')
            count=select.locator('option').count()
            for n in {0,count-1}:
                select.select_option(index=n)
                assert card.locator('.detail:visible').text_content().strip()
            if w<850:page.locator('[data-choice=llvm]').click()
            ir=card.locator('.llvm .code')
            assert ir.is_visible() and "define" in ir.text_content()
            assert page.evaluate("document.body.scrollWidth <= innerWidth")
        page.locator('#next').click()
        assert book.input_value()=="0"
        assert not errors,errors
        print(w,len(names),"chapters, hovers, menu, IR, wrap and overflow passed")
        if w>850 and len(sys.argv)>1:
            page.close()
            page=browser.new_page(viewport=dict(width=w,height=h),offline=True)
            page.set_content(Path('review.html').read_text())
            page.pdf(path=sys.argv[1],prefer_css_page_size=True,print_background=True)
        page.close()
    browser.close()
