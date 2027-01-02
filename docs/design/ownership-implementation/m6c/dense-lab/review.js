const el=id=>document.getElementById(id), v=id=>el(id).value;
const {rows,costs,noise}=JSON.parse(el("facts").textContent);
const fixed=(n,k=2)=>Number(n).toLocaleString('en-US',{maximumFractionDigits:k,minimumFractionDigits:k}),int=n=>fixed(n,0);
const names={dense:'Restricted · 72 B',slim:'Compact · 32 B',loc:'Identity directory',order:'Instruction order',math:'Recorded width',full:'Hooks enabled',slot:'Stamped slot · 48 B',chunk:'Paged stamped slot',block:'Paged + directory',rust:'Production',ix55:'Indexed',tile:'Tiled crate',cache:'4K pages + directory',direct:'No reclamation',word:'Native index'};
const get=(t,b,c='high',n=4096,p='native')=>rows.find(r=>r.trial===t&&r.impl===b+'-'+p&&r.case===c&&r.n===n);
const bar=(num,max,cls='')=>'<div class="track"><div class="fill '+cls+'" style="width:'+Math.min(100,Math.max(0,100*num/max))+'%"></div></div>';
const pretty=name=>names[name.replace(/-(native|release)$/,'')]||name;
function comparison(id,arr){
 const max=Math.max(...arr.flatMap(r=>[r[v('unit')].a[1],r[v('unit')].b[1]]));
 el(id).innerHTML=arr.map(r=>{
 const q=r[v('unit')],a=q.a[1],b=q.b[1];
 return '<div class="row"><strong>'+pretty(r.impl)+'<i>vs '+pretty(r.base)+'</i></strong><div><div class="pair"><span>'+fixed(a)+' → <b>'+fixed(b)+'</b></span><span>'+fixed(q.ratio[1])+'× ['+q.ci.map(x=>fixed(x)).join(', ')+']</span></div>'+bar(a,max,'ref')+bar(b,max)+'</div></div>'
 }).join('')
}
function stages(){
 const op=v('op')
 comparison('ladder',['slim','loc','order','math','full'].map(k=>get('step',k,op)).concat(get('diff','slot',op),get('diff','chunk',op)))
 comparison('crate',['rust','ix55','tile'].map(k=>get('anchor',k)))
}
function single(id,arr){
 const m=Math.max(...arr.map(x=>x[1]))
 el(id).innerHTML=arr.map(([k,a,cls])=>'<div class="row"><strong>'+k+'</strong><div><b>'+fixed(a,a>=1000?0:a<1?3:2)+'</b>'+bar(a,m,cls)+'</div></div>').join('')
}
function storage(){
 const ren={'pulse-release':'LLVM','pulse0':'Production','pulse55':'Indexed','alloc-range':'Intervals','alloc-tile':'Tile','alloc-full':'Directory','alloc-slot':'Slot','alloc-chunk':'Paged slot'};
 single('storage',costs.memory.filter(r=>r.n===+v('amount')&&ren[r.name]&&(r.name!='pulse-release'||!['alloc','net'].includes(v('cost')))).map(r=>[ren[r.name],r[v('cost')],r.name=='pulse-release'?'ref':'']))
 const prof={'probe-release':'LLVM','rust-val':'Production','index-val':'Indexed','tile-val':'Tile','slim-val':'Slim','full-val':'Directory','slot-val':'Slot','chunk-val':'Paged slot'}
 single('prof',costs.counters.filter(r=>r.case=='high'&&prof[r.name]).map(r=>[prof[r.name],r[v('event')],r.name=='probe-release'?'ref':'']))
}
const counts=[65533,65536,131069,131072,262141,262144];
function scales(){
 const n=+v('capacity');
 const all=[['Dense','#657e97'],['Full','#d25929'],['Paged','#007868']];
 const line=k=>counts.map(n=>{const r=get('growth',k==2?'block':'full','high',n);return r.wall[k?'b':'a'][1]})
 const max=Math.max(...all.flatMap((_,k)=>line(k)))*1.12;
 const x=i=>29+55*i,y=n=>158-129*n/max;
 let svg='<svg role="img" aria-label="Median wall nanoseconds per add near each power-of-two crossing" viewBox="0 0 334 184">';
 for(let k=0;k<4;k++){
   let a=k*max/4;
   svg+='<text x="0" y="'+(y(a)+3)+'" font-size="10">'+fixed(a,0)+'</text><path d="M22 '+y(a)+'H320" stroke="#dbe4e6"/>'
 }
 all.forEach(([tag,color],k)=>{
  const data=line(k)
  svg+='<text x="'+(25+k*103)+'" y="12" font-weight="650" font-size="11" fill="'+color+'">'+tag+'</text>';
  svg+='<polyline stroke="'+color+'" stroke-width="2" fill="none" points="'+data.map((a,i)=>x(i)+','+y(a)).join(' ')+'"/>';
  data.forEach((a,i)=>{svg+='<circle fill="'+color+'" cx="'+x(i)+'" cy="'+y(a)+'" r="'+(counts[i]==n?4:2.5)+'"/>'})
 })
 counts.forEach((a,i)=>{svg+='<text font-size="10" x="'+x(i)+'" y="174" text-anchor="middle">'+int(a)+'</text>'})
 el('curve').innerHTML=svg+'</svg><i>Median ns/add · equally spaced test points · paged uses 256 rows plus directory.</i>'
 single('cliff',all.map(([k],i)=>[k,line(i)[counts.indexOf(n)],['ref','hot',''][i]]))
}
const options=(id,a)=>el(id).innerHTML=a.map(x=>'<option>'+x+'</option>').join('')
const filters=['trial','case','profile','impl']
function reset(){
 filters.forEach(k=>el(k).value='All');list()
}
function list(){
 const arr=rows.filter(r=>filters.every(k=>v(k)=='All'||v(k)==r[k]));
 el('counts').textContent=arr.length+' comparisons · '+int(arr.reduce((s,r)=>s+r.pairs,0))+' pairs'
 el('list').innerHTML=arr.map(r=>{
  let q=r[v('metric')],z=q.ratio[1],mx=Math.max(1.15,q.ci[1]*1.05),mult=r.case=='middle'?r.n:r.case=='prune'?2:1;
  let unit=r.case=='middle'?'deletion':r.case=='prune'?'deleted add':r.case=='step'?'program':'unit';
  let f=x=>fixed(x*mult)
  const title=r.case+' · '+int(r.n*r.g)+' · '+r.profile+' / '+r.trial;
  const noiseRow=noise.cases.find(a=>a.file==[r.trial,r.profile,r.impl,r.allocator].join('-')+'.csv.gz'&&a.case==r.case&&a.n==r.n*r.g)
  return '<details class="item"><summary><i>'+title+'</i><div class="pair"><b>'+r.impl+' vs '+r.base+'</b> <b>'+fixed(z,3)+'×</b></div><div class="bar"><div style="left:'+100*q.ci[0]/mx+'%;width:'+100*(q.ci[1]-q.ci[0])/mx+'%"></div><b class="parity" style="left:'+100/mx+'%"></b><b style="left:'+100*z/mx+'%"></b></div><i>'+f(q.a[1])+' → '+f(q.b[1])+' ns/'+unit+' · 95% ['+q.ci.join(', ')+']</i></summary>'+
  '<p>'+r.pairs+' pairs. Candidate p05 / p50 / p95 / p99 in ns<br>'+q.b.map(f).join(' / ')+'</p><p>Session ratios<br>'+q.sessions.join(' · ')+'</p><i>Wall ratios on CPU 1 and 3 &nbsp; '+JSON.stringify(noiseRow.cpu1)+' / '+JSON.stringify(noiseRow.cpu3)+'</i><p>Wall phases, reference → candidate</p>'+
  ['Init','Emit or target','Finish','Count','Verify','Print','Drop'].map((k,j)=>'<div class="pair">'+k+'<b>'+f(r.phases[0][j])+' → '+f(r.phases[1][j])+'</b></div>').join('')+'</details>'
 }).join('')||'<p>No matching run. Reset the filters to see available combinations.</p>'
 el('list').scrollTop=0
}
el('filters').innerHTML=filters.map((k,i)=>'<label>'+['Study','Workload','Profile','Candidate'][i]+'<select id="'+k+'"></select></label>').join('')+'<label>Metric<select id="metric">'+el('unit').innerHTML+'</select></label>'
filters.forEach(k=>options(k,['All',...new Set(rows.map(r=>r[k]).sort())]))
options('capacity',counts);el('capacity').value='262144'
el('reset').onclick=reset
el('stats').innerHTML=[[int(rows.reduce((a,x)=>a+x.pairs,0)),'paired samples'],[rows.length,'comparisons'],['15.05 ns','stamped model'],['133.34 ns','actual tiled crate']].map(([n,k])=>'<div><b>'+n+'</b>'+k+'</div>').join('')+'<i style="color:#aec8d1;grid-column:1/-1">Native · 4,096 adds · separate cohorts</i>'
el('filters').onchange=list
el('unit').onchange=el('op').onchange=stages
el('event').onchange=el('cost').onchange=el('amount').onchange=storage
el('capacity').onchange=scales
stages();storage();scales();list()
