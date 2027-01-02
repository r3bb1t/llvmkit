"""Only transform isolated disposable copies. Preserve inherited visibility."""
from pathlib import Path
import shutil,sys,os
root=Path.cwd().parents[4]
P=Path(os.environ['P'])
key=sys.argv[1]
dst=P/key
assert key in ('tree','all','local')
dst.mkdir(exist_ok=False)
for f in ['Cargo.toml','Cargo.lock']:shutil.copy2(root/f,dst/f)
for f in ['crates','llvmkit']:shutil.copytree(root/f,dst/f,ignore=shutil.ignore_patterns('target','.git'))
if key!='local':
 p=dst/'crates/llvmkit-ir/src/dominators.rs'
 t=p.read_text().replace('HashSet, VecDeque','HashSet').replace('HashMap<ValueSlot, HashSet<ValueSlot>>','Parents<ValueSlot>').replace('HashMap<Block, HashSet<Block>>','Parents<Block>')
 i=t.index('        let reachable = self.reachable.contains(&block);',t.index('fn strictly_dominating_blocks'))
 j=t.index('    fn dominates_block_ids',i)
 t=t[:i]+"""        std::iter::successors(self.immediate_dominator(block),move |&b|self.immediate_dominator(b))
    }
    pub(crate) fn immediate_dominator(&self, block: ValueSlot) -> Option<ValueSlot> {
        self.dominators.get(&block)?.parent
    }
    pub(crate) fn dominator_depth(&self, block: ValueSlot) -> Option<usize> {
        self.dominators.get(&block).map(|b|b.depth)
    }
"""+t[j:]
 i=t.index('pub(super) fn compute_block_dominance')
 j=t.index('/// The predecessor map',i)
 t=t[:i]+Path('rpo.rs').read_text()+'\n'+t[j:]
 p.write_text(t)
if key!='tree':
 p=dst/'crates/llvmkit-transforms/src/scalar/dce.rs'
 t=p.read_text()
 # Retain scratch only while the invocation owns the queue. In a bounded
 # packet (<= 4), linear membership in reverse visitation order suffices.
 t=t.replace('    let mut original =','    let mut operands = Vec::new();\n    let mut previously_seen = HashSet::new();\n    let mut original =')
 i=t.index('        let mut previously_seen')
 j=t.index('        if !patch.erase',i)
 t=t[:i]+"""        previously_seen.clear();
        operands.clear();
        let packet=view.classify().operand_occurrences()?;
        let small=packet.size_hint().1.is_some_and(|n| n <= 4);
        for occurrence in packet.rev(){
            let operand=occurrence.erased_operand().resolve_global_reference().id();
            if if small{!operands.contains(&operand)}else{previously_seen.insert(operand)} {
                operands.push(operand);
            }
        }
"""+t[j:]
 p.write_text(t.replace('operands.into_iter().rev()','operands.iter().copied().rev()'))
