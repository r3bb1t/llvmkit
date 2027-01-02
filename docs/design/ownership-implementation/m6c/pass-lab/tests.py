"""Compile original integration tests as external crates against the overlay rlibs."""
from profile import *
libs=['llvmkit_ir','llvmkit_asmparser','llvmkit_transforms']
for folder,names in [('llvmkit-ir','analysis_preservation dominator_tree_basic analysis_basic analysis_providers single_pass_driver typed_edit_surface'),('llvmkit-transforms','dead_code_elimination'),('llvmkit-asmparser','memory_ssa cfg_edit_plan iterated_dominance_frontier ssa_repair')]:
    for k in names.split():
        here=P/'all/crates'/folder
        src=here/'tests'/(k+'.rs')
        args=['rustc','--crate-name',k,'--edition=2024','--test','-Coverflow-checks=yes','-L','dependency='+str(W/'cargo/release/deps')]
        for v in libs:args+=['--extern',v+'='+str(dep(v,'all'))]
        print(k,flush=True)
        sp.run([*args,src,'-o',P/'suite'],check=True,cwd=here,env=dict(os.environ,CARGO_MANIFEST_DIR=str(here)))
        sp.run([P/'suite','--test-threads=1'],cwd=here,check=True)
