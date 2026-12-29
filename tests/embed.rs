use erg::DummyVM;
use erg_common::config::ErgConfig;
use erg_common::error::MultiErrorDisplay;
use erg_common::python_util::exec_py_code_with_output;
use erg_compiler::HIRBuilder;
use erg_compiler::Transpiler;
use erg_compiler::artifact::Buildable;
use erg_compiler::module::SharedCompilerResource;

#[test]
fn test_vm_embedding() -> Result<(), ()> {
    let mut vm = DummyVM::default();
    vm.eval("print! \"Hello, world!\"".into()).map_err(|es| {
        es.write_all_stderr();
    })?;
    vm.eval("prin \"Hello, world!\"".into())
        .expect_err("should err");
    Ok(())
}

#[test]
fn test_transpiler_embedding() -> Result<(), ()> {
    let mut trans = Transpiler::default();
    let res = trans
        .transpile("print!(\"hello\", end:=\"\")".into(), "exec")
        .map_err(|es| {
            es.errors.write_all_stderr();
        })?;
    assert!(
        res.object
            .code()
            .ends_with("(print)(Str(\"hello\"),end=Str(\"\"),)\n")
    );
    let res = exec_py_code_with_output(res.object.code(), &[]).map_err(|_| ())?;
    assert!(res.status.success());
    assert_eq!(res.stdout, b"hello");
    Ok(())
}

#[test]
fn test_transpiler_embedding2() -> Result<(), ()> {
    let mut trans = Transpiler::default();
    let res = trans
        .transpile(
            "
print!(1, end:=\"\")
j = if False:
    do: 1
    do: 2
print!(j, end:=\"\")
for! [3, 4], i =>
    print!(i, end:=\"\")
c = !5
while! do! c < 7, do!:
    print!(c, end:=\"\")
    c.inc!()
"
            .into(),
            "exec",
        )
        .map_err(|es| {
            es.errors.write_all_stderr();
        })?;
    let res = exec_py_code_with_output(res.object.code(), &[]).map_err(|_| ())?;
    assert!(res.status.success());
    assert_eq!(res.stdout, b"123456");
    Ok(())
}

#[test]
fn test_transpiler_embedding3() -> Result<(), ()> {
    let mut trans = Transpiler::default();
    let res = trans
        .transpile(
            "
i = match [1, 2]:
    [2, 1] -> 0
    [1, 2] -> 1
print!(i, end:=\"\")
"
            .into(),
            "exec",
        )
        .map_err(|es| {
            es.errors.write_all_stderr();
        })?;
    let res = exec_py_code_with_output(res.object.code(), &[]).map_err(|_| ())?;
    assert!(res.status.success());
    assert_eq!(res.stdout, b"1");
    Ok(())
}

/// A `Ratio` is a `fractions.Fraction` at run time in the bytecode backend, so
/// the transpiler has to build one too -- writing the literal text bare made it
/// a Python float, and the two backends disagreed on `0.1 + 0.2`.
#[test]
fn test_transpiler_ratio() -> Result<(), ()> {
    let mut trans = Transpiler::default();
    let res = trans
        .transpile(
            "
print!(0.1 + 0.2, end:=\" \")
print!(1 / 3, end:=\" \")
print!(2 ** -1, end:=\"\")
"
            .into(),
            "exec",
        )
        .map_err(|es| {
            es.errors.write_all_stderr();
        })?;
    let res = exec_py_code_with_output(res.object.code(), &[]).map_err(|_| ())?;
    assert!(res.status.success());
    assert_eq!(res.stdout, b"0.3 1/3 0.5");
    Ok(())
}

/// `is!`/`isnot!` keep Erg's spelling in the AST; Python has neither bang.
#[test]
fn test_transpiler_identity() -> Result<(), ()> {
    let mut trans = Transpiler::default();
    let res = trans
        .transpile(
            "
print!(None is! None, end:=\" \")
print!(1 isnot! 2, end:=\"\")
"
            .into(),
            "exec",
        )
        .map_err(|es| {
            es.errors.write_all_stderr();
        })?;
    let res = exec_py_code_with_output(res.object.code(), &[]).map_err(|_| ())?;
    assert!(res.status.success());
    assert_eq!(res.stdout, b"True True");
    Ok(())
}

#[test]
fn test_transpiler_embedding4() -> Result<(), ()> {
    let mut trans = Transpiler::default();
    let res = trans
        .transpile(
            "
func x, y =
    z = 1 + y
    x + z

z = 2
print! func(z, 0), end:=\"\"
print! z, end:=\"\"
"
            .into(),
            "exec",
        )
        .map_err(|es| {
            es.errors.write_all_stderr();
        })?;
    let res = exec_py_code_with_output(res.object.code(), &[]).map_err(|_| ())?;
    assert!(res.status.success());
    assert_eq!(res.stdout, b"32");
    Ok(())
}

#[test]
fn test_builder() -> Result<(), ()> {
    let mods = ["math", "time"];
    let src = mods.into_iter().fold("".to_string(), |acc, module| {
        acc + &format!("_ = pyimport \"{module}\"\n")
    });
    let cfg = ErgConfig::string(src.clone());
    let shared = SharedCompilerResource::new(cfg.clone());
    let mut checker = HIRBuilder::inherit(cfg, shared);
    checker.build(src, "exec").map_err(|art| {
        art.errors.write_all_stderr();
    })?;
    Ok(())
}

/// The files a program needs besides itself are not written, but handed over.
#[test]
fn test_transpiler_modules() -> Result<(), ()> {
    let mut trans = Transpiler::default();
    let res = trans
        .transpile("print! 1".into(), "exec")
        .map_err(|es| es.errors.write_all_stderr())?;
    assert!(res.object.modules().is_empty());
    let mut trans = Transpiler::default();
    let src = "ac = import \"ansicolor\"\nprint! ac.RED";
    let res = trans
        .transpile(src.into(), "exec")
        .map_err(|es| es.errors.write_all_stderr())?;
    let names = res
        .object
        .modules()
        .iter()
        .map(|module| module.path.file_name().unwrap().to_string_lossy())
        .collect::<Vec<_>>();
    assert_eq!(names, ["ansicolor.py", "_runtime.py"]);
    Ok(())
}
