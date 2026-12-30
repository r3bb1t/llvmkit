"""Compile outside the crate so private construction and sealing matter."""
def register(pair):
    setup = """    make_guard!(key);
    let (mut f,entry)=Function::new(key)?;
    let (selector,wide)=f.parameters();
    let test=f.condition();
    let header=f.append_block::<()>()?;
    let join=f.append_block::<(i64,)>()?;
    let exit=f.append_block::<()>()?;
"""
    def trial(name,valid,invalid,code="E0277",before=""):
        pair(name,valid,invalid,code,before,pre=setup)
    def branch(dest,src="header",other="&exit",condition="test"):
        return f"let _done={src}.cond_br(&mut f,{condition},{dest},{other}).map_err(|e|e.reason)?;"
    loop=branch("ThisBlock")
    typed=branch("ThisBlock.incoming((wide,))","join")
    finish="let header=header.ret(&mut f,1)?;"
    close="let header=header.seal(&mut f).map_err(|e|e.reason)?;"
    split="let (dest,body)=header.split();"
    switch="let (header,mut sw)=header.switch(&mut f,selector,&exit)?;"
    trial("move_borrow",loop,branch("&header"),"E0382")
    trial("move_borrow_phi",typed,branch("join.incoming((wide,))","join"),"E0382")
    trial("wrong_condition",loop,branch("ThisBlock",condition="selector"),"E0308")
    trial("wrong_self_width",typed,branch("ThisBlock.incoming((selector,))","join"))
    trial("missing_self_phi",typed,branch("ThisBlock","join"))
    trial("extra_self_phi",loop,branch("ThisBlock.incoming((wide,))"))
    trial("wrong_other_phi",branch("ThisBlock",other="join.incoming((wide,))"),branch("ThisBlock",other="&join"))
    trial("unconditional_loop","let _h=header.br(&mut f,ThisBlock)?;","let _h=header.br(&mut f,&header)?;","E0382")
    trial("switch_self_default","let _s=header.switch(&mut f,selector,ThisBlock)?;",
          "let _s=header.switch(&mut f,selector,&header)?;","E0382")
    trial("self_default_missing","let _s=join.switch(&mut f,selector,ThisBlock.incoming((wide,)))?;",
          "let _s=join.switch(&mut f,selector,ThisBlock)?;")
    trial("no_relative_case","sw.add_case(&mut f,1_i32,&header)?;",
          "sw.add_case(&mut f,1_i32,ThisBlock)?;",before=switch)
    trial("no_relative_entry","entry.br(&mut f,&header)?;","entry.br(&mut f,ThisBlock)?;")
    trial("no_relative_after_seal",branch("&exit"),loop,before=close)
    trial("no_relative_after_split",branch("&dest","body"),branch("ThisBlock","body"),before=split)
    trial("no_relative_after_split_seal","body.br(&mut f,&exit)?;","body.br(&mut f,ThisBlock)?;",
          before=split+"dest.seal(&mut f).map_err(|e|e.reason)?;")
    trial("no_reseal","header.ret(&mut f,0)?;",close,"E0599",close)
    trial("no_double_ret","let _id=header.id();","let _h=header.ret(&mut f,0)?;","E0599",finish)
    trial("no_double_branch","let _id=header.id();",loop,"E0599",finish)
    trial("no_split_after_ret","let _label=header.id();",split,"E0599",finish)
    trial("no_split_after_switch","sw.add_case(&mut f,2_i32,&header)?;",split,"E0599",switch)
    trial("no_split_twice","let _id=dest.id();",split,"E0382",split)
    trial("no_double_switch","sw.finish(&mut f)?;",switch,"E0599",switch)
    trial("no_target_after_seal","entry.br(&mut f,&exit)?;","entry.br(&mut f,&header)?;",before=close)
    trial("no_target_after_both","entry.br(&mut f,&exit)?;","entry.br(&mut f,&header)?;",before=finish+close)
    trial("no_saved_before_move","entry.br(&mut f,to)?;"+finish,finish+"entry.br(&mut f,to)?;",
          "E0505","let to=header.incoming(());")
    trial("no_stale_before_seal","entry.br(&mut f,to)?;"+close,close+"entry.br(&mut f,to)?;",
          "E0505",finish+"let to=&header;")
    trial("late_no_reopen","let _id=header.id();",finish,"E0599",finish+"let header=header.add_phi::<i64>(&mut f)?;")
    trial("late_no_old_shape","entry.br(&mut f,header.incoming((wide,)))?;","entry.br(&mut f,&header)?;",
          before="let header=header.add_phi::<i64>(&mut f)?;")
    trial("late_no_old_borrow","entry.br(&mut f,to)?;let _h=header.add_phi::<i64>(&mut f)?;",
          "let _h=header.add_phi::<i64>(&mut f)?;entry.br(&mut f,to)?;","E0505","let to=&header;")
    trial("late_no_bypass","let _h=header.ret(&mut f,1)?;","let _h=header.add_phi::<i64>(&mut f)?;","E0599",close)
    trial("single_clone","let _id=header.id();","let _dup=header.clone();","E0599")
    trial("borrowed_map_move","let h=map.remove(&0).unwrap();let _h=h.ret(&mut f,1)?;",
          "let h=map.get_mut(&0).unwrap();let _h=h.ret(&mut f,1)?;","E0507","let mut map=HashMap::from([(0,header)]);")
    trial("uniform_map","map.insert(1,exit);",finish+"map.insert(1,header);",
          "E0308","let mut map=HashMap::<u8,BasicBlock<'_>>::new();")
    trial("single_plain_switch","sw.add_case(&mut f,7_i32,&header)?;","sw.add_case(&mut f,7_i64,&header)?;",before=switch)
    trial("single_nonconstant","sw.add_case(&mut f,7_i32,&header)?;","sw.add_case(&mut f,selector,&header)?;",before=switch)
    trial("single_scoped","sw.with_cases(&mut f,|c|c.add_case(7_i32,&header))?;",
          "sw.with_cases(&mut f,|c|c.add_case(7_i32,&join))?;",before=switch)
    trial("single_scoped_escape","let _id=sw.with_cases(&mut f,|c|c.id());",
          "let _writer=sw.with_cases(&mut f,|c|c);","lifetime may not live long enough",switch)
    foreign="""    make_guard!(key2);
    let (mut g,other)=Function::new(key2)?;
    let target=g.append_block::<()>()?;
"""
    trial("foreign_self_phi",typed,branch("ThisBlock.incoming((g.parameters().1,))","join"),"E0716",foreign)
    trial("foreign_other_target",loop,branch("ThisBlock",other="&target"),"E0716",foreign)
    trial("foreign_condition",loop,branch("ThisBlock",condition="g.condition()"),"E0716",foreign)
    trial("foreign_graph",finish,"let _h=header.ret(&mut g,1)?;","E0716",foreign)
    trial("sealed_target_trait","let _id=header.id();","struct Fake; impl<'a> BranchTarget<'a,()> for Fake {}")
    write="let _x=header.builder(&mut f).int_add(wide,3_i64)?;"
    trial("builder_after_ret","let _id=header.id();",write,"E0599",finish)
    trial("builder_after_switch","let _id=header.id();",write,"E0599",switch)
    trial("builder_after_cond","let _id=header.id();",write,"E0599",loop+"let header=_done;")
    trial("builder_after_split",write.replace("header","body"),write,"E0382",split)
    trial("builder_after_seal",write,write.replace("wide,","selector,"),"E0308",close)
    trial("scoped_after_ret","let _id=header.id();","let _id=header.with_builder(&mut f,|b|b.int_add(wide,1))?;","E0599",finish)
    trial("scope_writer_escape","let _x=header.with_builder(&mut f,|w|w.int_add(wide,1))?;",
          "let _x=header.with_builder(&mut f,|w|w);","lifetime may not live long enough")
    trial("writer_ends","let _=w.int_add(wide,3)?;"+finish,
          finish+"let _=w.int_add(wide,3)?;","E0505","let mut w=header.builder(&mut f);")
    trial("writer_graph_loan","let _=w.int_add(wide,3)?;let _=f.parameters();",
          "let _=f.parameters();let _=w.int_add(wide,3)?;","E0502","let mut w=header.builder(&mut f);")
    trial("borrowed_writer_ret","let _=w.int_add(wide,3)?;","let _=w.ret(3)?;","E0599","let mut w=header.builder(&mut f);")
    trial("foreign_writer_argument",write,write.replace("wide,","g.parameters().1,"),"E0716",foreign)
    trial("foreign_observation","let _=f.add_rhs(_x);","let _=g.add_rhs(_x);","E0716",foreign+write)
    trial("infer_plain","let plain=f.append_block()?;entry.br(&mut f,&plain)?;",
          "let plain=f.append_block::<(i64,)>()?;entry.br(&mut f,&plain)?;")
    trial("stale_split_reference","entry.br(&mut f,to)?;"+split,split+"entry.br(&mut f,to)?;","E0505","let to=&header;")
