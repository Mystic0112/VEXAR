use std::{env, fs, io, path::PathBuf};

const PNG: &str = "../ui/assets/icone.png";

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed={PNG}");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }
    let saida = env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("OUT_DIR unavailable"))?;
    let icone = PathBuf::from(saida).join("vexar.ico");
    let png = fs::read(PNG)?;
    fs::write(&icone, para_ico(&png)?)?;
    let caminho = icone
        .to_str()
        .ok_or_else(|| io::Error::other("Non-UTF-8 icon path"))?;
    winresource::WindowsResource::new()
        .set_icon(caminho)
        .set("ProductName", "VEXAR")
        .set("FileDescription", "VEXAR")
        .set("InternalName", "vexar")
        .set("OriginalFilename", "vexar.exe")
        .compile()
}

fn para_ico(png: &[u8]) -> io::Result<Vec<u8>> {
    // Windows Vista e posteriores aceitam PNG RGBA diretamente dentro de um ICO.
    fn dimensao(png: &[u8], offset: usize) -> Option<u8> {
        let bytes: [u8; 4] = png.get(offset..offset + 4)?.try_into().ok()?;
        let valor = u32::from_be_bytes(bytes);
        match valor {
            256 => Some(0),
            1..=255 => u8::try_from(valor).ok(),
            _ => None,
        }
    }
    let erro = || io::Error::other("Expected a PNG icon of up to 256x256 pixels");
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") || png.get(12..16) != Some(b"IHDR") {
        return Err(erro());
    }
    let largura = dimensao(png, 16).ok_or_else(erro)?;
    let altura = dimensao(png, 20).ok_or_else(erro)?;
    let tamanho = u32::try_from(png.len()).map_err(io::Error::other)?;
    let mut ico = vec![0, 0, 1, 0, 1, 0, largura, altura, 0, 0, 1, 0, 32, 0];
    ico.extend(tamanho.to_le_bytes());
    ico.extend(22_u32.to_le_bytes());
    ico.extend_from_slice(png);
    Ok(ico)
}
