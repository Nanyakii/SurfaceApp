//! Compatibilidade (v0.6.5): todos os Surface Book 1, 2 e 3, todos os
//! tamanhos de tela, Windows 11 preferencial e Windows 10 sem os recursos
//! que só existem no 11. Leve: só leitura de registro, sem crate nova.

use crate::reg::{read_sz, Root};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowsKind {
    Windows11,
    Windows10,
    Older,
    Unknown,
}

impl WindowsKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Windows11 => "Windows 11",
            Self::Windows10 => "Windows 10",
            Self::Older => "Windows anterior ao 10",
            Self::Unknown => "Windows (versão não identificada)",
        }
    }
    /// Recurso que só existe no Windows 11 só aparece/funciona no 11.
    pub fn shows_windows11_only(self) -> bool {
        matches!(self, Self::Windows11)
    }
}

/// Build 22000+ é Windows 11; 10240..21999 é Windows 10.
pub fn kind_from_build(build: u32) -> WindowsKind {
    match build {
        22000..=u32::MAX => WindowsKind::Windows11,
        10240..=21999 => WindowsKind::Windows10,
        1..=10239 => WindowsKind::Older,
        0 => WindowsKind::Unknown,
    }
}

pub fn windows_kind() -> WindowsKind {
    let build = read_sz(
        Root::Hklm,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "CurrentBuildNumber",
    )
    .and_then(|s| s.trim().parse::<u32>().ok())
    .unwrap_or(0);
    kind_from_build(build)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceBook {
    Book1,
    Book2,
    Book3,
    OtherSurface,
    Unknown,
}

impl SurfaceBook {
    pub fn label(self) -> &'static str {
        match self {
            Self::Book1 => "Surface Book 1",
            Self::Book2 => "Surface Book 2",
            Self::Book3 => "Surface Book 3",
            Self::OtherSurface => "Microsoft Surface",
            Self::Unknown => "Surface Book (modelo não identificado)",
        }
    }
    /// Resoluções nativas conhecidas de cada geração (13,5" e 15").
    /// A lista real de modos vem sempre do driver, isto é só referência.
    pub fn native_resolutions(self) -> &'static [(u32, u32)] {
        match self {
            Self::Book1 => &[(3000, 2000)],
            Self::Book2 | Self::Book3 => &[(3000, 2000), (3240, 2160)],
            _ => &[],
        }
    }
}

pub fn book_from_product_name(name: &str) -> SurfaceBook {
    let n = name.to_ascii_lowercase();
    if n.contains("surface book 3") {
        SurfaceBook::Book3
    } else if n.contains("surface book 2") {
        SurfaceBook::Book2
    } else if n.contains("surface book") {
        SurfaceBook::Book1
    } else if n.contains("surface") {
        SurfaceBook::OtherSurface
    } else {
        SurfaceBook::Unknown
    }
}

pub fn detected_book() -> SurfaceBook {
    let name = read_sz(
        Root::Hklm,
        r"HARDWARE\DESCRIPTION\System\BIOS",
        "SystemProductName",
    )
    .unwrap_or_default();
    book_from_product_name(&name)
}

/// Aviso mostrado em Sistema & Logs quando não é Windows 11.
/// No Windows 11 retorna None: funciona tudo, sem essa opção.
pub fn windows11_only_note(kind: WindowsKind) -> Option<&'static str> {
    match kind {
        WindowsKind::Windows11 => None,
        _ => Some(
            "Recursos somente do Windows 11 ficam ocultos neste Windows, porque não existem aqui. O resto do SurfaceApp funciona normal.",
        ),
    }
}

pub const NON_WINDOWS_MESSAGE: &str =
    "Infelizmente o SurfaceApp só funciona no Windows. O download continua disponível para usar num PC com Windows 10 ou 11.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_decides_windows_10_or_11() {
        assert_eq!(kind_from_build(26100), WindowsKind::Windows11);
        assert_eq!(kind_from_build(22000), WindowsKind::Windows11);
        assert_eq!(kind_from_build(19045), WindowsKind::Windows10);
        assert_eq!(kind_from_build(0), WindowsKind::Unknown);
        assert!(WindowsKind::Windows11.shows_windows11_only());
        assert!(!WindowsKind::Windows10.shows_windows11_only());
        assert!(windows11_only_note(WindowsKind::Windows11).is_none());
        assert!(windows11_only_note(WindowsKind::Windows10).is_some());
    }

    #[test]
    fn all_surface_book_generations_recognized() {
        assert_eq!(book_from_product_name("Surface Book"), SurfaceBook::Book1);
        assert_eq!(book_from_product_name("Surface Book 2"), SurfaceBook::Book2);
        assert_eq!(book_from_product_name("Surface Book 3"), SurfaceBook::Book3);
        assert_eq!(SurfaceBook::Book1.native_resolutions(), &[(3000, 2000)]);
        assert!(SurfaceBook::Book2.native_resolutions().contains(&(3240, 2160)));
        assert!(SurfaceBook::Book3.native_resolutions().contains(&(3000, 2000)));
    }
}
