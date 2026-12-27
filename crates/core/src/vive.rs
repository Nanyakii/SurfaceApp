//! Fast parallel ViVeTool v0.3.4 integration with full Priority + State parsing!
//! - Queries all feature IDs in parallel threads (~1.5 s instead of ~20 s).
//! - Properly detects Priority (e.g., Security(9) locks that User(8) cannot override,
//!   and Service/ImageOverride features already enabled natively by Windows!).

use crate::config::{install_dir, Config};
use std::collections::BTreeMap;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const VIVETOOL_BUNDLED_VERSION: &str = "0.3.4";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViveState {
    Enabled,
    Disabled,
    Default,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct ViveStatus {
    pub state: ViveState,
    pub priority_name: String,
    pub priority_num: Option<u32>,
    pub raw_line: String,
}

impl ViveStatus {
    /// True if Windows locked this feature at Priority >= 9 (e.g. Security=9 or ImageOverride=15),
    /// meaning standard ViVeTool User priority (8) cannot override it.
    pub fn is_locked_higher_priority(&self) -> bool {
        self.priority_num.map(|p| p > 8).unwrap_or(false)
    }

    pub fn is_user_override(&self) -> bool {
        self.priority_num == Some(8)
    }
}

pub struct ViveFeatureDef {
    pub id: u32,
    pub category: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub note: &'static str,
}

pub const VIVE_FEATURES: &[ViveFeatureDef] = &[
    ViveFeatureDef {
        id: 62816659,
        category: "Desempenho",
        title: "Resposta rápida ao abrir apps (mais recente)",
        description: "Dá um impulso rápido no processador ao abrir menus e programas. Costuma já vir ativo no Windows atual.",
        note: "Principal recurso de agilidade.",
    },
    ViveFeatureDef {
        id: 60716524,
        category: "Desempenho",
        title: "Resposta rápida ao abrir apps (Parte 1)",
        description: "Versão anterior do impulso de abertura de menus e aplicativos.",
        note: "Pode não existir em versões mais recentes.",
    },
    ViveFeatureDef {
        id: 61391826,
        category: "Desempenho",
        title: "Resposta rápida ao abrir apps (Parte 2)",
        description: "Complemento para picos rápidos ao abrir aplicativos.",
        note: "Pode não existir em versões mais recentes.",
    },
    ViveFeatureDef {
        id: 48433719,
        category: "Desempenho",
        title: "Aceleração de interface do Windows",
        description: "Melhora a velocidade de resposta de janelas e menus do sistema.",
        note: "Opcional; exige reiniciar.",
    },
    ViveFeatureDef {
        id: 61754985,
        category: "Menu Iniciar",
        title: "Menu Iniciar: redimensionar e personalizar",
        description: "Libera novas opções de tamanho, seções e organização do Menu Iniciar.",
        note: "Funciona melhor junto com o pacote 61161244.",
    },
    ViveFeatureDef {
        id: 61161244,
        category: "Menu Iniciar",
        title: "Pacote de recursos de setembro/2026",
        description: "Base para novos recursos visuais do Windows 11.",
        note: "Costuma já vir ativo nesta versão do Windows.",
    },
    ViveFeatureDef {
        id: 59213768,
        category: "Barra de tarefas",
        title: "Barra de tarefas: escolher a posição",
        description: "Adiciona nas Configurações a opção de mover a barra para o topo ou laterais.",
        note: "",
    },
    ViveFeatureDef {
        id: 61090762,
        category: "Barra de tarefas",
        title: "Barra de tarefas menor",
        description: "Permite reduzir a altura e o tamanho dos ícones na barra de tarefas.",
        note: "",
    },
    ViveFeatureDef {
        id: 62353331,
        category: "Barra de tarefas",
        title: "Barra móvel e Pesquisa redesenhada",
        description: "Libera os controles atualizados da barra de tarefas e da pesquisa.",
        note: "O resultado varia conforme a versão do Windows.",
    },
    ViveFeatureDef {
        id: 62762248,
        category: "Pesquisa",
        title: "Novas configurações da Pesquisa",
        description: "Libera a página renovada de opções da Pesquisa do Windows.",
        note: "",
    },
    ViveFeatureDef {
        id: 60813048,
        category: "Menu de contexto",
        title: "Menu do botão direito personalizável",
        description: "Novo menu do botão direito mais rápido e fácil de organizar.",
        note: "Principal do conjunto com 49453572 e 61934903.",
    },
    ViveFeatureDef {
        id: 49453572,
        category: "Menu de contexto",
        title: "Menu do botão direito: complemento 1",
        description: "Recurso de apoio usado junto ao menu personalizável (60813048).",
        note: "",
    },
    ViveFeatureDef {
        id: 61934903,
        category: "Menu de contexto",
        title: "Menu do botão direito: complemento 2",
        description: "Segundo complemento do novo menu do botão direito.",
        note: "",
    },
    ViveFeatureDef {
        id: 59728252,
        category: "Sistema e pacotes",
        title: "Animação moderna ao ligar e desligar",
        description: "Troca os pontinhos girando pela animação nova de inicialização.",
        note: "Pode estar bloqueado por política do próprio Windows.",
    },
    ViveFeatureDef {
        id: 57048231,
        category: "Sistema e pacotes",
        title: "Pacote de recursos de novembro/2025",
        description: "Base de pré-requisito para novos itens de interface.",
        note: "",
    },
];

pub fn find_vivetool_exe() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("tools").join("ViVeTool").join("ViVeTool.exe"));
            if let Some(parent) = dir.parent() {
                candidates.push(parent.join("tools").join("ViVeTool").join("ViVeTool.exe"));
            }
        }
    }
    candidates.push(install_dir().join("tools").join("ViVeTool").join("ViVeTool.exe"));
    candidates.push(PathBuf::from(
        r"ViVeTool.exe",
    ));
    candidates.into_iter().find(|p| p.exists())
}

/// Query all feature IDs IN PARALLEL (~1.5 s instead of ~20 s sequentially!).
pub fn query_all_parallel() -> Result<BTreeMap<u32, ViveStatus>, String> {
    let exe = find_vivetool_exe()
        .ok_or_else(|| "ViVeTool.exe não encontrado (pasta tools\\ViVeTool).".to_string())?;

    let mut handles = Vec::with_capacity(VIVE_FEATURES.len());
    for f in VIVE_FEATURES {
        let exe_c = exe.clone();
        let id = f.id;
        handles.push(std::thread::spawn(move || (id, query_single(&exe_c, id))));
    }

    let mut map = BTreeMap::new();
    for h in handles {
        if let Ok((id, st)) = h.join() {
            map.insert(id, st);
        }
    }
    Ok(map)
}

fn query_single(exe: &PathBuf, id: u32) -> ViveStatus {
    let out = Command::new(exe)
        .args(["/query", &format!("/id:{id}")])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    let Ok(out) = out else {
        return ViveStatus {
            state: ViveState::Unknown,
            priority_name: String::new(),
            priority_num: None,
            raw_line: "erro ao executar ViVeTool".to_string(),
        };
    };

    let txt = String::from_utf8_lossy(&out.stdout).to_string();
    let lower = txt.to_ascii_lowercase();

    if lower.contains("no configuration") {
        return ViveStatus {
            state: ViveState::Default,
            priority_name: "Padrão".to_string(),
            priority_num: None,
            raw_line: "Padrão (não configurado)".to_string(),
        };
    }

    let mut state = ViveState::Default;
    let mut priority_name = String::new();
    let mut priority_num = None;

    for line in txt.lines() {
        let l = line.trim();
        let ll = l.to_ascii_lowercase();
        if ll.starts_with("state") {
            if ll.contains("enabled") {
                state = ViveState::Enabled;
            } else if ll.contains("disabled") {
                state = ViveState::Disabled;
            } else {
                state = ViveState::Default;
            }
        } else if ll.starts_with("priority") {
            if let Some((_, rhs)) = l.split_once(':') {
                let rhs = rhs.trim();
                priority_name = rhs.to_string();
                if let (Some(lp), Some(rp)) = (rhs.rfind('('), rhs.rfind(')')) {
                    if rp > lp + 1 {
                        priority_num = rhs[lp + 1..rp].trim().parse::<u32>().ok();
                    }
                }
            }
        }
    }

    ViveStatus {
        state,
        priority_name: priority_name.clone(),
        priority_num,
        raw_line: format!("{:?} · {}", state, priority_name),
    }
}

pub fn set_feature(id: u32, enable: bool, cfg: &mut Config) -> Result<String, String> {
    let exe = find_vivetool_exe()
        .ok_or_else(|| "ViVeTool.exe não encontrado (pasta tools\\ViVeTool).".to_string())?;

    let verb = if enable { "/enable" } else { "/reset" };
    let out = Command::new(&exe)
        .args([verb, &format!("/id:{id}")])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("falha ao rodar ViVeTool: {e}"))?;

    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let combined = format!("{stdout} {stderr}").to_ascii_lowercase();

    if combined.contains("successfully") || (out.status.success() && !combined.contains("error") && !combined.contains("failed") && !combined.contains("unable")) {
        if enable {
            if !cfg.vive_ativados.contains(&id) {
                cfg.vive_ativados.push(id);
            }
        } else {
            cfg.vive_ativados.retain(|&x| x != id);
        }
        cfg.reiniciar_pendente = true;
        cfg.reiniciar_pendente_boot_s = Some(crate::current_boot_epoch_secs());
        let _ = cfg.save();
        crate::log::append("VIVE", &format!("{verb} /id:{id}: OK"));
        Ok(if enable {
            format!("Recurso {id} ativado. Reinicie o PC para aplicar.")
        } else {
            format!("Recurso {id} voltou ao padrão. Reinicie o PC.")
        })
    } else {
        let msg = if !stderr.is_empty() { stderr } else { stdout };
        Err(format!(
            "Não foi possível alterar o recurso (precisa do Modo Administrador?): {msg}"
        ))
    }
}

pub fn reset_all_activated(cfg: &mut Config) -> usize {
    let ids = cfg.vive_ativados.clone();
    let mut ok = 0;
    for id in ids {
        if set_feature(id, false, cfg).is_ok() {
            ok += 1;
        }
    }
    ok
}
