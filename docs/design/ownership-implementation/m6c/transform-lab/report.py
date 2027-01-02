"""One embedded, offline review. All data and display strings come from the lab."""
from pathlib import Path
import json,html,re
from pygments import highlight
from pygments.formatters import HtmlFormatter
from pygments.lexers import RustLexer
def read(f):return Path(f).read_text()
rows=json.loads(read('evidence/summary.json'))
lsp=json.loads(read('evidence/lsp.txt').split('\n',1)[1])
fmt=HtmlFormatter(nowrap=True,style='github-dark')
def example(file,start,stop,word):
    raw=read(file).split(start,1)[1].split(stop,1)[0].strip()
    src=highlight(start+raw,RustLexer(),fmt)
    v=lsp[file]
    group={k.split(' ')[0]:z for k,z in v.items() if word in k and k.startswith(('hover','definition','completion'))}
    doc=group['hover'].replace(chr(96)*3+'rust','').replace(chr(96)*3,'').strip()
    hints=' · '.join(dict.fromkeys(t.removeprefix(': ') for line,t in v['hints'] if line<=9 and 'Edit' in t or line<=9 and 'Operand' in t))
    doc=re.sub(r'\n{3,}', '\n\n',doc)
    methods=[s for s in group['completion'] if s not in ['into','try_into']]
    return '<pre class="code">'+src+'</pre><p>Inferred <code>'+html.escape(hints)+'</code></p><h4>Hover · rust-analyzer 1.96</h4><pre class="hover">'+html.escape(doc)+'</pre><h4>Method suggestions · selection</h4><div class="tokens">'+''.join('<code>'+html.escape(m)+'</code>' for m in methods)+'</div><p>Definition opens <b>'+html.escape(group['definition'][0])+'</b>.</p>'
# Preserve spacing exactly. The source splits immediately before a function.
add=example('client.rs','pub fn simplify(', 'pub fn combine(', 'add.replace_with(lhs);')
binary=example('opclient.rs','pub fn constants_first(', 'pub fn identities(', 'binary.set_operands(rhs, lhs)')
noise=sorted(x for run in json.loads(read('evidence/steal.json')).values() for x in run if x is not None)
heap={}
for line in read('evidence/heap.txt').splitlines():
    worker,k,n,peak,*_=line.split()
    heap.setdefault(k[4:],{})[worker]=int(peak)
template=read('review.template')
for k,v in dict(rows=json.dumps(rows,separators=(',',':')),heap=json.dumps(heap),
        pairs=f"{sum(r['pairs'] for r in rows):,}",cells=len(rows),rust=add,roles=binary,style=fmt.get_style_defs('.code'),
        steal=round((noise[(len(noise)-1)//2]+noise[len(noise)//2])/2,1)).items():
    assert '@'+k+'@' in template
    template=template.replace('@'+k+'@',str(v))
assert not re.search('@[a-z]+@',template)
Path('index.html').write_text(template)
