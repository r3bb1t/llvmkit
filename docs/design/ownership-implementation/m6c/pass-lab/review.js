const el=id=>document.getElementById(id), teal='#007868', rust='#b35323', blue='#254f77', opts=(id,m)=>el(id).innerHTML=Object.entries(m).map(([v,s])=>`<option value="${v}">${s}</option>`).join('');
const fmt=n=>n.toLocaleString('en-US',{maximumSignificantDigits:3}), time=n=>n>=1e9?fmt(n/1e9)+' s':n>=1e6?fmt(n/1e6)+' ms':n>=1000?fmt(n/1000)+' µs':fmt(n)+' ns',size=n=>Math.abs(n)>=1e6?fmt(n/1e6)+' MB':Math.abs(n)>=1e3?fmt(n/1e3)+' kB':n+' B';
const get=(t,k,n)=>D.rows.find(x=>x.trial===t&&x.key===k&&x.n===n);
const ratio=m=>`${fmt(m[2])}× [${fmt(m[3])}, ${fmt(m[4])}]`;
function bars(rows,unit=fmt){
 const max=Math.max(...rows.map(r=>r[1]));
 return '<div class="bars">'+rows.map(([label,n,c])=>`<div class="bar"><div><span>${label}</span><b>${unit(n)}</b></div><i><em style="background:${c};width:${100*n/max}%"></em></i></div>`).join('')+'</div>'
}
function pair(id,r){
 const v=r.wall;
 el(id).innerHTML=bars([['Before',v[0],rust],['Experiment',v[1],teal]],time)+`<div class="wash"><b>${ratio(v)}</b><small>Paired ratio and 95% interval</small></div>`
}
pair('local',get('quietlocalcheck','pipe_many',64));pair('edit',get('proof','each',1024));
el('cache').innerHTML=bars([['Discard all',512,rust],['Local rescan',71,blue],['Maintain exact count',8,teal]]);
el('caches').textContent='Same maintenance on LLVM, 512 adds per body, 63 hot edits. Rust model / LLVM '+ratio(get('same','hot',512).wall)+'.';
el('storage').innerHTML=bars([['Original links',1,blue],...['scan_add','fixed_add','churn_star'].map((k,i)=>[['Sequential scan','Typed inputs','After slot reuse'][i],get('adaptive',k,65536).wall[2],i===2?rust:teal])],n=>fmt(n)+'×');
function curve(){
 const m=el('trend').value, key={pipeline:'pipe_many',dom:'dom_chain',mask:'demand_masked'}[m];
 const select=(ts,side,c,name)=>[name,c,D.rows.filter(x=>x.key===key&&ts.includes(x.trial)).map(x=>[x.n,x.wall[side]/x.r]).sort((a,b)=>a[0]-b[0])];
 const base=m==='mask'?['masks']:['native','scale'];
 const series=[select(base,0,blue,'LLVM'),select(base,1,rust,'Current')];
 if(m==='pipeline')series.push(select(['quietbounded'],1,teal,'Local check'));
 if(m==='dom')series.push(select(['reference','deep'],1,teal,'Combined'));
 const all=series.flatMap(x=>x[2]),logs=j=>all.map(x=>Math.log10(x[j])),x0=Math.min(...logs(0)),x1=Math.max(...logs(0)),y0=Math.floor(Math.min(...logs(1))),y1=Math.ceil(Math.max(...logs(1))),
 X=n=>55+(Math.log10(n)-x0)/(x1-x0)*281,Y=n=>183-(Math.log10(n)-y0)/(y1-y0)*165;
 let s='<svg role="img" aria-label="Median wall time by input size" class="chart" viewBox="0 0 358 218" style="font:11px system-ui;fill:#445e6f">';
 for(let p=y0;p<=y1;p++){let y=Y(10**p);s+=`<path d="M55 ${y}H336" stroke="#d7e2e4"/><text x="49" y="${y+4}" text-anchor="end">${time(10**p)}</text>`}
 const ticks=m==='dom'?[4,32,256,2048,16384]:m==='pipeline'?[4,16,64,256,1024]:[8,64,256];
 for(const n of ticks)s+=`<text x="${X(n)}" y="204" text-anchor="middle">${n}</text>`;
 for(const [name,c,pts] of series) {
    s+=`<polyline points="${pts.map(([x,y])=>X(x)+','+Y(y)).join(' ')}" fill="none" stroke="${c}" stroke-width="2.4"/>`;
    for(const [x,y] of pts)s+=`<circle cx="${X(x)}" cy="${Y(y)}" r="4" fill="${c}" stroke="white"><title>${name} · ${x} · ${time(y)}</title></circle>`
 }
 el('plot').innerHTML=s+'</svg>';
 el('legend').innerHTML=series.map(([label,c])=>`<b style="--c:${c}">${label}</b>`).join('');
 el('observation').innerHTML={
 pipeline:'<div class="big">127 module walks</div><p>Two dirty passes per function. At 64 functions, verification consumed about 93% of instrumented time. A local recheck helps on a closed corpus.</p><div class="wash shade"><b>8.01× LLVM</b> at 512 functions even with local checks. The production library has no such proof yet.</div>',
 dom:'<div class="big">87.5× → 9.34×</div><p>Time relative to LLVM at 512 edges in separate pairs. Replacing sets of ancestors with immediate parents and intervals cuts work.</p><div class="wash shade">Still 36.9× LLVM on a 16,384-edge chain. A new graph layout alone cannot settle this.</div>',
 mask:'<div class="big">18.40× LLVM</div><p>Live demand propagates through 256 XOR and AND pairs. All returned masks matched the independent expectation.</p><div class="wash shade">The unused-result case gave only 2.06×. Workload selection changes the conclusion.</div>'
 }[m]
}
el('trend').onchange=curve;curve();
const title=k=>k.replaceAll('_',' ');
for(const [id,d] of [['memory',D.memory],['event',D.events]])opts(id,Object.fromEntries(Object.entries(d).map(([k,v])=>[k,title(k)+' · '+v.n+' × '+v.r])));
function mem(){
 const m=D.memory[el('memory').value];
 el('memchart').innerHTML=bars([['Current',m.kit[1],rust],['Combined',m.all[1],teal]],size);
 el('memnote').innerHTML=[['Current','kit'],['Combined','all'],['LLVM','ref']].map(([label,k])=>`<p><b>${label}</b> · ${fmt(m[k][3]/1024)} MiB peak<br>${k==='ref'?'':fmt(m[k][0])+' allocations · '+size(m[k][2])+' net'}</p>`).join('')
}
function events(){const d=D.events[el('event').value];el('events').innerHTML=bars([['Current',d.kit,rust],['Combined',d.all,teal],['LLVM',d.ref,blue]])}
el('memory').onchange=mem;el('event').onchange=events;mem();events();
const groups={
 'Passes vs LLVM':['native','release','scale','masks','rebuild'],
 'Combined overlay':['reference','deep','train','integrated'],
 'Closed verifier':['quietlocalcheck','quietbounded','localcheck','bounded'],
 'Pass framework':['kitpm','refpm'],
 'Edits & placement':['updates','direct','proof','verifiedarg','motion'],
 'Borrowed reads':['borrow','lower'],
 'Restricted readers':['slice','readerfull','readerwide','readerpage','sets','flatwalk','pagewalk','segments','adaptive'],
 'Cache model':['locality','delta','upper','same','localref']
};
const notes=['Current pass library. Different algorithm coverage, setup and role payloads apply. Rebuild uses native LLVMCore only.',
'Combined means parent intervals and DCE scratch in a real copy. Deep includes stress cases with fewer repetitions.',
'Exact independent numeric fixtures only. Quiet denotes a repeat without a concurrent build. Full input and output checks.',
'The case lists the two pipelines in order. Typed is a static tuple. Long has eight no-ops. Instrument counts callbacks.',
'Primitive LLVM edits lack the full Rust authority and analysis protocol. Proof reuses formal dominance only for checked adds. Pair moves each add after the first before it.',
'Private reader kernels with reduced payload. Warm holds one analysis reference. External callbacks cannot run under the borrow.',
'Restricted model. Roles and reverse counts differ from the full APIs. Lifetime includes synthetic graph generation. Churn reuses alternate slots.',
'Limited exact occurrence count. Eight bodies, hot or round-robin edits. Same maintains the count in both languages. Upper compares against an LLVM rescan.'];
const studied=t=>Object.keys(groups).find(g=>groups[g].includes(t));
const stages=['Input','Check in','Prepare','Action','Check out','Consume','Destroy'];
opts('group',{'':'All studies',...Object.fromEntries(Object.keys(groups).map(k=>[k,k]))});
function trials(){
 const group=el('group').value, ts=group?groups[group]:Object.values(groups).flat();
 opts('trial',{'':'All comparisons',...Object.fromEntries(ts.map(t=>{const x=D.rows.find(v=>v.trial===t);return[t,t+' · '+x.right+' / '+x.left]}))});
 show()
}
function item(x){
 const key=el('clock').value,m=x[key],d=key==='life'?1:x.r,c=m[4]<1?teal:m[3]>1?rust:blue;
 const at=n=>Math.min(100,Math.max(0,50+25*Math.log10(n)));
 const stage=stages.map((s,i)=>`<div><span>${s}</span><span>${time(x.phase[0][i])}</span><span>${time(x.phase[1][i])}</span></div>`).join('');
 return `<details class="cell"><summary><div class="pill">${x.trial} · ${x.pairs} pairs</div>
 <div class="spread"><b>${x.key} · ${x.n}</b><span class="ratio" style="color:${c}">${fmt(m[2])}×</span></div>
 <div class="axis" style="--c:${c}"><i></i><b style="left:${at(m[3])}%;width:${at(m[4])-at(m[3])}%"></b><em style="left:${at(m[2])}%"></em></div>
 <div class="spread"><small>${x.left} → ${x.right}</small><small>95%　${fmt(m[3])} – ${fmt(m[4])}</small></div>
 <b>${time(m[0]/d)} → ${time(m[1]/d)}</b></summary>
 <p class="note">${notes[Object.keys(groups).indexOf(studied(x.trial))]}</p>
 <small>p95　${time(m[5]/d)} → ${time(m[6]/d)}<br>Wall action ratios across sessions<br>${x.sessions.map(fmt).join(' · ')}<br>Guest steal windows　${D.noise[x.trial].map(v=>v==null?'—':fmt(v)+'%').join(' · ')}</small>
 <div class="detail"><div><b>Wall × ${x.r}</b><span>${x.left}</span><span>${x.right}</span></div>${stage}</div><small>Phase medians for the full batch. All phases use wall time here, even when CPU is selected.</small></details>`
}
function show(){
 const q=el('query').value.toLowerCase(),t=el('trial').value,g=el('group').value;
 const a=D.rows.filter(x=>(!g||groups[g].includes(x.trial))&&(!t||x.trial===t)&&[x.trial,x.key,title(x.key),x.left,x.right,String(x.n)].some(k=>k.includes(q)));
 a.sort((x,y)=>x.key.localeCompare(y.key)||x.n-y.n);
 el('description').textContent=g||t?notes[Object.keys(groups).indexOf(g||studied(t))]:'Mixed contracts. Expand a row for scope. Use Passes vs LLVM for production measurements.';
 el('total').textContent=a.length+' comparisons · '+a.reduce((s,x)=>s+x.pairs,0).toLocaleString('en-US')+' paired samples';
 el('list').innerHTML=a.map(item).join('')
}
el('query').oninput=show;el('group').onchange=trials;el('trial').onchange=show;el('clock').onchange=show;
el('reset').onclick=()=>{el('group').value=el('query').value='';el('clock').value='wall';trials()};
el('group').value='Passes vs LLVM';trials();
