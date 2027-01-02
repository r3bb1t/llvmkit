from pathlib import Path
import os,subprocess as sp,sys,time,json,resource
root=Path(os.environ['N'])
w=Path(os.environ['W'])
old=Path('../performance-lab').resolve()
kind=sys.argv[1]
where=root/kind
env=dict(os.environ,W=str(where),LK_ABLATION='55')
if not where.exists():
    where.mkdir()
    lab=Path(sp.check_output(['python3',old/'fork.py','--index'],env=env,text=True).strip())
    (where/'path').write_text(str(lab))
    src=where/'index/crates/llvmkit-ir/src'
    p=src/'use_list.rs'
    raw=p.read_text()
    i=raw.index('impl FromIterator')
    j=raw.index('#[cfg(test)]',i)
    raw=raw[:i].replace('UseList','Irregular')+raw[i:j]+Path('ranges.rs').read_text()+'\n'+raw[j:]
    p.write_text(raw)
    if kind in ('tile','visit'):
        p=src/'llvm_context.rs'
        raw=p.read_text().replace('values: boxcar::Vec<ValueData>,','values: Tiles,').replace('values: boxcar::Vec::new(),','values: Tiles::default(),')
        p.write_text(raw+'\n'+Path('tile.rs').read_text())
    if kind=='visit':
        # No external user callback while holding any cell borrow.
        p=src/'instruction.rs'
        raw=p.read_text()
        start=raw.index('    /// Snapshot the instruction',raw.index('pub enum Classified'))
        p.write_text(raw[:start]+"""
    #[doc(hidden)]
    pub fn bench_roles(&self) -> IrResult<usize>{
        let view=self.view();
        view.module.require_live(view.id)?;
        let mut count=0usize;
        view.data().kind.visit_operand_cells(
            |block| BlockId::<Dyn,B>::from_raw(view.module.id(), block),
            |cell,role|{core::hint::black_box((cell.slot(),role));count+=1;}
        );
        Ok(count)
    }
""" +raw[start:])
lab=Path((where/'path').read_text())
for mode in sys.argv[2:]:
    target=Path(os.environ['CARGO_TARGET_DIR'])
    fmt='release' if mode in ['val','layout'] else mode
    binary='layout' if mode=='layout' else 'speed'
    cmd=['cargo','build','--profile',fmt,'--locked','--bin',binary,'-j2']
    if mode=='val':cmd+=['--features','rustix/use-libc']
    now=time.monotonic()
    sp.run(cmd,cwd=lab,check=True,env={**env,**({'RUSTFLAGS':'-Ctarget-cpu=native'} if fmt=='native' else {})})
    out=w/(kind+'-'+mode)
    import shutil
    shutil.copy2(target/fmt/binary,out)
    if mode=='layout':
        Path('evidence/'+kind+'.txt').write_bytes(sp.check_output([out],env=env))
    print(mode,round(time.monotonic()-now,3),out.stat().st_size,flush=True)
