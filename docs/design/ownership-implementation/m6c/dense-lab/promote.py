"""Representation transition control. Builds both encodings from the A3 source."""
from reuse import *
s=reuse().replace('static IDS: AtomicU64 = AtomicU64::new(0);','')
s=s.replace('let owner = IDS','let owner = crate::IDS')
s=s.replace('u64::from(self.inputs[0].def)','self.inputs[0].def as u64').replace('u64::from(self.inputs[1].def)','self.inputs[1].def as u64')
s=s.replace('ffff_ffff)as u32','ffff_ffff)as K').replace('>>32)as u32','>>32)as K')
sub=s[s.index('use std::collections'):].replace('use timer::','use crate::timer::').replace('#[cfg(wide)]','').replace('#[cfg(not(wide))]\ntype K = u32;','')
sub=sub.replace('use Fault::*;', 'use Fault::*;')
text=s+'\nstatic IDS:AtomicU64=AtomicU64::new(0);\nmod wide_pool{\n'+sub+'\n'+Path('promote.rs').read_text()+'\n}'
build('transition',text,ir=False,extra=['--cfg','directory','--cfg','ordered','--cfg','typed','--cfg','custom','-Coverflow-checks=yes','--test'])
sp.run([W/'transition','--nocapture'],check=True)
