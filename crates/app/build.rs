fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=../../assets/app.ico");
    // `compile_for_everything` linka o recurso em todos os artefatos do crate (binário,
    // exemplos e testes). O manifesto é obrigatório para WS_EX_LAYERED em janela filha
    // (sem `supportedOS` do Windows 8 o CreateWindowExW falha com erro 87).
    let result = embed_resource::compile_for_everything("app.rc", embed_resource::NONE);
    if result != embed_resource::CompilationResult::Ok
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
    {
        println!("cargo:warning=falha ao embutir app.rc (icone, versao e manifesto): {result:?}");
    }
}
