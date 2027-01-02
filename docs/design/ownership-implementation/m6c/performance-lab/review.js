"use strict";
const el=id=>document.getElementById(id), val=id=>el(id).value;
const {rows,noise,counts,growth,heap}=JSON.parse(el("facts").textContent);
const A="#14647c",B="#b34023",T="#187357";
const fmt=(x,n=2)=>Number(x).toLocaleString("en-US",{maximumFractionDigits:n});
const tag={capacity:"Model · growth boundaries",quiet:"Matched rerun · general builders",main:"Arithmetic and admissions",scale:"Scaling · 16 to 100k",wide:"Frontend and transformation",scans:"Traversal",lift:"LifterSession",schedule:"Incremental scheduling",isolate:"Individual controls",joint:"Combined copy",core:"Native LLVMCore",allocator:"jemalloc screen",tight:"Restricted graph rerun",kernel:"Storage model",kextra:"Storage model · extras",stride:"Sharing pattern",stress:"Stress · 262k"};
const order=["quiet","main","scale","wide","scans","lift","schedule","isolate","joint","stride","core","allocator","tight","kernel","kextra","stress","capacity"];
const names={high:"High fan-out",repeat:"Repeated operand",bounded:"Bounded fan-out",independent:"Two shared inputs",fp:"Double add",dynamic:"Retained dynamic pair",protected:"Protected position",gep:"Nested field GEP",fold:"Constant folding",cfg:"Branches and PHIs",edit:"Build, replace and erase",cmp:"Equality and extension",step:"Whole program",literal:"Literals",memory:"Typed store and load",aggregate:"256-element array",inst:"Instructions",operands:"Operand roles",reverse:"Reverse uses",switch:"Repeated destination"};
const label=s=>names[s]||s;
function nice(s){
 if(s=="llvm-core")return "LLVM rebuilt Core";
 if(s.startsWith("llvm-")||s.startsWith("wide-")||s=="stride-native"||s=="traverse-release")return "LLVM";
 if(s.startsWith("rust-")||s.startsWith("wrust")||["scan","sprod","lift"].includes(s))return "LLVMKit";
 if(s.startsWith("ix55")||s.startsWith("iw"))return "Indexed copy";
 if(s.startsWith("ab"))return "Overlay "+s.split("-")[0].slice(2);
 if(s.startsWith("ix"))return "Indexed "+s.split("-")[0].slice(2);
 return s;
}
const unique=xs=>Array.from(new Set(xs));
function opts(id,list,display=x=>x,fav){
 const node=el(id),old=fav??node.value;
 node.replaceChildren(...unique(list).map(x=>new Option(display(x),x)));
 if(Array.from(node.options).some(o=>o.value==old))node.value=old;
}
const key=r=>r.impl+"|"+r.base+"|"+r.allocator;
const file=r=> [r.trial,r.profile,r.impl,r.allocator].join("-")+".csv.gz";
function choose(boot=false){
 const t=val('trial'), all=rows.filter(r=>r.trial===t);
 opts("profile",all.map(x=>x.profile),x=>({reference:"Native vs prebuilt",boundary:"Non-inlined",entity:"Cranelift entity",core:"Rebuilt Core",overflow:"Overflow checks"}[x]||x),boot?"native":undefined);
 const p=all.filter(r=>r.profile===val("profile"));
 opts("pair",p.map(key),s=>{const [i,b,a]=s.split("|");return nice(i)+" / "+nice(b)+(a=="system"?"":" · "+a)},boot?"rust-native|llvm-native|system":undefined);
 const list=p.filter(r=>key(r)===val("pair"));
 opts("work",list.map(r=>r.case).sort((a,b)=>(a==="high"?-1:b==="high"?1:a.localeCompare(b))),label,boot?"high":undefined);
 const line=list.filter(r=>r.case===val("work")).sort((a,b)=>a.n*a.g-b.n*b.g);
 opts("size",line.map(r=>r.n*r.g),x=>fmt(x),boot?4096:undefined);
 show(line);
}
const write=(id,t)=>el(id).innerHTML=t;
function bars(id,items,places=1){
 const max=Math.max(.00001,...items.map(x=>x[1]));
 write(id,items.map(([name,v,col])=>'<div class="bar"><span>'+name+'<b>'+fmt(v,places)+'</b></span><em><i style="width:'+Math.max(0,100*v/max)+'%;background:'+(col||A)+'"></i></em></div>').join(""));
}
const dot=(color,name)=>'<span style="color:'+color+'"><i class="dot"></i> '+name+'</span>';
function plot(id,sets,log=false,guide=false){
 const w=Math.max(210,el(id).clientWidth),h=231,left=47,right=w-19,top=16,bottom=h-31;
 const pts=sets.flatMap(s=>s.data),xs=unique(pts.map(p=>p.x)).sort((a,b)=>a-b);
 const scale=x=>log?Math.log2(x):x;
 const lo=scale(xs[0]),hi=scale(xs.at(-1)),max=1.09*Math.max(guide?1:0.01,...pts.map(p=>p.hi??p.y));
 const X=x=>hi===lo?(right+left)/2:left+(right-left)*(scale(x)-lo)/(hi-lo);
 const Y=y=>bottom-(bottom-top)*y/max;
 let svg='<svg role="img" aria-label="'+id+' chart" viewBox="0 0 '+w+' '+h+'">';
 const line=(x,y,j,k,c,dash="")=>'<line x1="'+x+'" y1="'+y+'" x2="'+j+'" y2="'+k+'" stroke="'+c+'" '+dash+'/>';
 for(let a=0;a<5;a++){
   let v=max*a/4,y=Y(v);
   svg+=line(left,y,right,y,"#dce4e1")+'<text text-anchor="end" x="'+(left-6)+'" y="'+(y+4)+'">'+compact(v)+'</text>';
 }
 if(guide)svg+=line(left,Y(1),right,Y(1),T,'stroke-dasharray="4 3"');
 let last=-100;
 for(const x of xs){
   let cx=X(x);
   if(x!==xs.at(-1)&&(cx-last<46||right-cx<46))continue;
   last=cx;svg+='<text x="'+cx+'" text-anchor="middle" y="'+(h-10)+'">'+compact(x)+'</text>';
 }
 for(let {data,col} of sets){
   if(data.length<64)svg+='<polyline stroke-width="2.3" fill="none" stroke="'+col+'" points="'+data.map(p=>X(p.x)+","+Y(p.y)).join(" ")+'"/>';
   for(let p of data){
    const x=X(p.x),y=Y(p.y);
    if(p.lo!=null)svg+=line(x,Y(p.lo),x,Y(p.hi),col,'stroke-width="2"')+line(x-4,Y(p.lo),x+4,Y(p.lo),col)+line(x-4,Y(p.hi),x+4,Y(p.hi),col);
    if(data.length>=64)svg+=line(x,bottom,x,y,col);
    svg+='<circle cx="'+x+'" cy="'+y+'" r="'+(data.length>32?1.6:p.selected?5:3.3)+'" fill="'+col+'"><title>'+fmt(p.x)+' · '+fmt(p.y,3)+'</title></circle>';
   }
 }
 write(id,svg+"</svg>");
}
function compact(v){return v>=1000?fmt(v/1000,1)+"k":fmt(v,v>=100?0:v>=10?1:2)}
const table=(heads,items)=>'<div class="overflow"><table><thead><tr>'+heads.map(h=>'<th>'+h+'</th>').join('')+'</tr></thead><tbody>'+items.map(r=>'<tr>'+r.map(i=>'<td>'+i+'</td>').join('')+'</tr>').join('')+'</tbody></table></div>';
function show(all){
 const metric=val("metric"), r=all.find(x=>x.n*x.g==val("size")), m=r[metric], t=r.trial;
 const restricted=/dense|pages|split|opaque|entity/.test(r.impl+r.base);
 const indicator=r.impl==="full-checked"?"Production vs the identical native profile with overflow checks enabled.":restricted?"Restricted graph · i64, one block, no general verifier.":r.impl.startsWith("ab8")?"Incomplete deletion-index control.":/^(ix|iw|ab)/.test(r.impl)?"Experimental storage in the real crate.":"Unchanged implementations.";
 const note={capacity:"All requests are charged, including the batch capacity probe. Nearly identical counts straddle a growth boundary. Use the exact request selector.",lift:"One request covers seven steps. Finish includes verification.",scans:"Emission here is traversal. Initial construction is timed in init.",wide:"Time per loop iteration. Edit includes replacement and erasure in finish. Switch measures cases, not separate instructions.",allocator:"Both processes preload jemalloc.",schedule:"Counts include all functions. Branches between chunks count as emission.",stride:"Each suffix gives the divisor of the total producing uses of x. Burst clusters them, stride distributes them."};
 write("qual",indicator+" "+(note[t]||"Each request is one builder operation.")+" "+r.pairs+" paired samples · "+m.sessions.length+" restarts.");
 const tile=(title,v,text,col)=>'<div class="box"><h4>'+title+'</h4><strong class="big '+col+'">'+v+'</strong><small>'+text+'</small></div>';
 write("tiles",tile(nice(r.base),fmt(m.a[1]),"reference · ns per request","a")+tile(nice(r.impl),fmt(m.b[1]),"candidate · ns per request","b")+tile("Paired median",fmt(m.ratio[1],3)+"×","95% CI "+m.ci.map(x=>fmt(x,3)).join(" – "),"t"));
 const legend=dot(A,nice(r.base))+dot(B,nice(r.impl));
 write("legend",legend);write("legend2",legend);
 plot("trend",["a","b"].map((k,i)=>({col:i?B:A,data:all.map(z=>({x:z.n*z.g,y:z[metric][k][1],selected:z===r}))})),true);
 plot("effect",[{col:T,data:all.map(z=>({x:z.n*z.g,y:z[metric].ratio[1],lo:z[metric].ci[0],hi:z[metric].ci[1],selected:z===r}))}],true,true);
 const phases=["Init",t=="scans"?"Traversal":"Emit","Finish","Audit","Verify","Print","Drop"];
 write("phases",table(["Region","Reference","Candidate"],phases.map((s,i)=>[s,fmt(r.phases[0][i]),fmt(r.phases[1][i])])));
 const sensitivity=noise.find(v=>v.file===file(r)&&v.n==r.n*r.g&&v.case===r.case);
 const j=metric.endsWith("cpu")?1:0;
 write("noise",'<p class="note">One-sided upper bound <b>'+fmt(m.upper,3)+'×</b></p>'+(metric.startsWith("total")?"":table(["Order or CPU","Median ×"],["ab","ba","cpu1","cpu3"].map(k=>[k.toUpperCase(),fmt(sensitivity[k][j],3)]))));
 bars("sessions",m.sessions.map((v,i)=>["Session "+(i+1)+" · CPU "+(i%2?3:1),v,T]),3);
 write("raw",table(["Series","p05","p50","p95","p99"],["a","b","ratio"].map((k,i)=>[["Ref","Test","Ratio"][i],...m[k].map(v=>fmt(v,3))]))+'<p><code>data/'+file(r)+'</code></p><p class="note">'+r.base+' → '+r.impl+' · '+r.allocator+' · '+r.g+' group(s). A ratio of medians will generally differ from a median of paired ratios.</p>');
}
function cost(){
 const group=counts.filter(a=>a[1]+" "+a[2]==val('cg'));
 const name={"probe-release":"LLVM","rust-val":"Production","index-val":"Indexed copy"};
 bars("counts",group.map(([e,s,n,v,p],i)=>[name[e],p.emit[0]/n,[A,B,T][i]]));
 write("reads",table(["Per request","Reads","Writes","Cond. branches"],group.map(([e,s,n,v,p])=>[name[e],...[1,2,9].map(j=>fmt(p.emit[j]/n,1))])));
}
function pulse(){
 const points=growth.points.filter(p=>p[0]===val("pulse")&&p[1]===val("sharing")&&p[2]==val("range")&&p[3]<=8192);
 plot("spikes",[{col:B,data:points.map(p=>({x:p[3],y:p[4]}))}]);
 const peak=points.reduce((a,b)=>a[4]>b[4]?a:b);
 write("peak","Peak at "+fmt(peak[3])+" · "+fmt(peak[4])+" ns/add · "+fmt(peak[5])+" allocations and "+fmt(peak[8])+" requested bytes in that window.");
 plot("bins",[false,true].map(big=>({col:big?B:A,data:growth.bins.filter(p=>p[0]===val("pulse")&&p[1]===val("sharing")&&p[3]===big).map(p=>({x:(p[2]+1)*8192,y:p[5]}))})));
}
function mem(){
 const data=growth.memory.filter(p=>p[1]===val("memcase")&&p[2]==val("memsize"));
 const labels={"pulse-release":"LLVM",pulse0:"Production",pulse1:"Inline copy",pulse55:"Indexed copy",memdense:"Dense model",mempages:"Paged model",memsplit:"Split model"};
 bars("dirty",data.map(p=>[labels[p[0]],p[4],p[0]==="pulse0"?B:p[0].startsWith('mem')?T:A]));
 write("alloc",table(["Rust","Alloc / op","Resizes / op","B / op"],data.filter(r=>r.length>8).map(r=>[labels[r[0]],fmt(r[8],6),fmt(r[10],6),fmt(r[11])])));
}
opts("trial",order.filter(t=>rows.some(r=>r.trial===t)),x=>tag[x],"quiet");
opts("cg",counts.map(r=>r[1]+" "+r[2]),x=>x,"high 4096");
opts("sharing",["high","bounded","independent","repeat"],label);
opts("memcase",["high","bounded","fold","independent","named"],label);
opts("memsize",[4096,32768,100000],x=>fmt(x),100000);
for(const id of ["trial","profile","pair","work","size","metric"])el(id).onchange=()=>choose();
for(const id of ["sharing","pulse","range"])el(id).onchange=pulse;
for(const id of ["memcase","memsize"])el(id).onchange=mem;
el("cg").onchange=cost;
write("meta",fmt(rows.reduce((a,b)=>a+b.pairs,0))+" pairs · "+rows.length+" configurations");
bars("inside",[["1 · int_add",2900,B],["2 · link instruction",1939,A],["3 · push instruction",1410,A],["4 · reverse uses",912,T]]);
bars("layout",[["LLVM fixed binary and uses",136,A],["LLVMKit binary payload",24,B],["Instruction payload union",96,B],["Instruction data",184,B],["Value record",320,B],["Compact binary row",72,T]]);
bars("heap",Object.entries(heap).map(([k,v])=>[k,v,B]));
choose(true);cost();pulse();mem();
window.addEventListener("resize",()=>{choose();pulse()});
