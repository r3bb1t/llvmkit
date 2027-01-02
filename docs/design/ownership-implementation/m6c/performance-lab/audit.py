from compile import *
for name,fork,policies in [('actual',False,[0]),('inline',True,[7]),('indexed','index',[7,23,39,55])]:
    exe='audit-'+name
    build(exe,Path('audit.rs').read_text(),fork=fork)
    for k in policies:
        print(exe,k,flush=True)
        sp.run([W/exe],env=dict(os.environ,LK_ABLATION=str(k)),check=True)
