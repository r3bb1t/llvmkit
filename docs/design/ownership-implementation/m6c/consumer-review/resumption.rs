// Appended only to the temporary probe copy. Same program, real builders.
#[cfg(test)]
#[test]
fn resume_after_add() -> Result<(), IrError> {
    let mut session = LifterSession::new(Module::branded::<Cpu, _>("lifted")?, PROGRAM)?;
    for _ in 0..3 {
        session.step()?;
    }
    let before = session.module.instruction_count()?;
    let error = session.step().expect_err("the invalid local must refuse");
    println!("injected refusal {error:?}");
    assert_eq!(session.pc, 4);
    assert_eq!(session.module.instruction_count()?, before + 2);
    println!("prefix {}", session.module);
    let joined = std::thread::spawn(move || -> Result<_, IrError> {
        // Failure is between the add and register assignment. Apply that
        // assignment once. A blind retry would publish a duplicate add.
        let (dst, value) = session.pending.expect("exact completed prefix");
        {
            let mut k = session.module.layout_token();
            let m = k.module();
            let mut b =
                SsaBuilder::for_function(&mut k, m.resolve(session.function)?, &mut session.state)?;
            b.switch_to_block(session.cursor.expect("add has an open cursor"))?;
            b.def_int_var(session.registers[dst], value)?;
        }
        session.pending = None;
        drive(&mut session, false)?;
        session.finish()
    })
    .join()
    .unwrap()?;
    assert_eq!(joined.instruction_count(), 9);
    std::fs::write(std::env::var("RECOVERED").unwrap(), joined.to_string()).unwrap();
    Ok(())
}
