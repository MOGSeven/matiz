//! Presets de fabrica. Os do usuario ficam em `Config::presets`.
use crate::{Camada, Cor, Direcao, Iluminacao, Mistura, Preset, TipoEfeito};

/// Cada cor no formato 0xRRGGBB.
fn paleta(cores: &[u32]) -> Vec<Cor> {
    cores.iter().map(|&c| Cor::nova((c >> 16) as u8, (c >> 8) as u8, c as u8)).collect()
}

fn preset(nome: &str, efeito: TipoEfeito, cores: &[u32], velocidade: f32, tamanho: f32, direcao: Direcao) -> Preset {
    Preset { nome: nome.into(), iluminacao: Iluminacao { efeito, cores: paleta(cores), velocidade, brilho: 1.0, tamanho, direcao, camadas: Vec::new() } }
}

/// O efeito principal precisa agradar sozinho: e o que aparece nos dispositivos que animam pelo proprio chip.
fn com(mut p: Preset, efeito: TipoEfeito, cores: &[u32], (velocidade, tamanho): (f32, f32), mistura: Mistura, opacidade: f32) -> Preset {
    p.iluminacao.camadas.push(Camada { ativa: true, efeito, cores: paleta(cores), velocidade, tamanho, direcao: Direcao::Direita, opacidade, mistura });
    p
}

pub fn de_fabrica() -> Vec<Preset> {
    categorias().into_iter().flat_map(|(_, lista)| lista).collect()
}

/// Os mesmos presets, agrupados para a interface. A ordem e a de exibicao.
pub fn categorias() -> Vec<(&'static str, Vec<Preset>)> {
    use Direcao::*;
    use Mistura::{Clarear, Mascara, Multiplicar, Somar};
    use TipoEfeito::*;
    vec![
        (
            "Cores fixas",
            vec![
                preset("Vermelho fixo", Fixo, &[0xff0000], 0.5, 0.5, Direita),
                preset("Branco quente", Fixo, &[0xff9c4a], 0.5, 0.5, Direita),
                preset("Azul elétrico", Fixo, &[0x0050ff], 0.5, 0.5, Direita),
            ],
        ),
        (
            "Quentes",
            vec![
                preset("Lareira", Fogo, &[0xff2800, 0xff6e00, 0xffbe28], 0.5, 0.5, Direita),
                preset("Pôr do sol", Gradiente, &[0xff2a00, 0xff7a00, 0xff0066, 0x5a00b4], 0.5, 0.5, Direita),
                preset("Sentinela", Varredura, &[0xff0000], 0.55, 0.2, Direita),
                preset("Coração", Batimento, &[0xff0020], 0.5, 0.5, Direita),
            ],
        ),
        (
            "Frios",
            vec![
                preset("Oceano", OndaCores, &[0x0028ff, 0x00b4ff, 0x00ffc8], 0.35, 0.7, Direita),
                com(preset("Mar luminoso", OndaCores, &[0x0046dc, 0x000f5a, 0x005078], 0.25, 0.8, Esquerda), Vagalumes, &[0x00ffc8, 0x64ffff], (0.4, 0.8), Somar, 1.0),
                preset("Fogo azul", Fogo, &[0x0032ff, 0x0096ff, 0xa0f0ff], 0.6, 0.5, Direita),
                preset("Cometa azul", Cometa, &[0x00a0ff, 0x00000c], 0.5, 0.6, Direita),
                com(preset("Nevasca", Aurora, &[0x1e50b4, 0x3c8cdc, 0x1e3c8c], 0.5, 0.6, Direita), Chuva, &[0xffffff, 0xb4dcff], (0.35, 0.6), Clarear, 1.0),
            ],
        ),
        (
            "Neon",
            vec![
                preset("Neon", OndaCores, &[0xff00a0, 0x7800ff, 0x00dcff], 0.5, 0.6, Esquerda),
                preset("Vórtice", Espiral, &[0xff00c8, 0x3c00ff, 0x00e6ff], 0.5, 0.5, Direita),
                com(preset("Circuito", Perseguicao, &[0x00ffd2, 0xff00aa], 0.5, 0.4, Direita), Plasma, &[0x3c00a0, 0x004664], (0.4, 0.5), Somar, 1.0),
                com(preset("Arco-íris na chuva", OndaArcoIris, &[0xff0000], 0.35, 0.8, Direita), Chuva, &[0xffffff], (0.6, 0.9), Mascara, 0.96),
            ],
        ),
        (
            "Natureza",
            vec![
                preset("Aurora boreal", Aurora, &[0x00ff78, 0x00c8ff, 0x7800ff], 0.4, 0.6, Direita),
                preset("Ondulação esmeralda", OndaCores, &[0x00ff50, 0x002810], 0.45, 0.5, Expandir),
                com(preset("Floresta encantada", Plasma, &[0x00a028, 0x004614, 0x288c00], 0.25, 0.4, Direita), Vagalumes, &[0xffe650, 0xc8ff28], (0.5, 0.7), Clarear, 1.0),
                com(
                    com(preset("Noite de tempestade", Aurora, &[0x1e50c8, 0x3c14a0, 0x142878], 0.6, 0.5, Direita), Chuva, &[0x5082ff], (0.7, 0.5), Somar, 0.45),
                    Relampago,
                    &[0xe6ebff, 0x000000],
                    (0.5, 0.6),
                    Somar,
                    1.0,
                ),
                com(preset("Maré cheia", Mare, &[0x0032ff, 0x0096ff, 0x00ffdc], 0.45, 0.3, Direita), Ondulacao, &[0xffffff, 0x78ffff], (0.4, 0.3), Multiplicar, 0.3),
            ],
        ),
        (
            "Pastel",
            vec![
                preset("Algodão-doce", OndaCores, &[0xff64aa, 0x6eaaff, 0xbe82ff], 0.3, 0.8, Direita),
                com(preset("Cerejeira", Gradiente, &[0xff5a96, 0xdc3c8c, 0xff8c8c], 0.5, 0.5, Direita), Faiscas, &[0xffffff, 0xffdce6], (0.4, 0.5), Somar, 0.8),
            ],
        ),
        (
            "Jogos",
            vec![
                preset("Duelo", Alternar, &[0xff0000, 0x0032ff], 0.4, 1.0, Direita),
                com(preset("Vitória", Ondulacao, &[0xffaa00, 0xff6e00], 0.6, 0.6, Direita), Faiscas, &[0xffffff, 0xffe696], (0.7, 0.4), Somar, 1.0),
                preset("Carregando", Empilhar, &[0x00ff64, 0x00dcc8], 0.5, 0.3, Direita),
                preset("Termômetro da GPU", Temperatura, &[0x0050ff, 0x00ff64, 0xffb400, 0xff0000], 0.5, 0.5, Direita),
            ],
        ),
        (
            "Festa",
            vec![
                preset("Arco-íris", OndaArcoIris, &[0xff0000], 0.5, 0.7, Direita),
                com(preset("Pista de dança", RodaCores, &[0xff0078, 0xffc800, 0x00ff8c, 0x0078ff], 0.6, 0.8, Direita), Perseguicao, &[0xffffff], (0.4, 0.3), Mascara, 0.85),
            ],
        ),
        (
            "Relaxar",
            vec![
                preset("Arco-íris calmo", CicloCores, &[0xff0000, 0xffb400, 0x00ff00, 0x00ffff, 0x0000ff, 0xff00ff], 0.2, 0.5, Direita),
                preset("Respiração violeta", Respiracao, &[0x8c00ff], 0.35, 0.5, Direita),
                preset("Céu estrelado", Faiscas, &[0xffffff, 0x96beff, 0xffd296], 0.3, 0.45, Direita),
            ],
        ),
    ]
}
#[cfg(test)]
mod testes {
    use super::*;
    use crate::{efeitos, Config};

    #[test]
    fn nomes_unicos_e_valores_normalizados() {
        let lista = de_fabrica();
        assert_eq!([lista[0].nome.as_str(), lista[1].nome.as_str()], ["Vermelho fixo", "Branco quente"]);
        assert_eq!(lista[0].iluminacao, Iluminacao::fixa(Cor::nova(255, 0, 0)));

        let mut normal = Config { presets: lista.clone(), ..Default::default() };
        normal.normalizar();
        assert_eq!(normal.presets, lista);

        for (k, a) in lista.iter().enumerate() {
            for b in &lista[k + 1..] {
                assert!(a.nome.to_lowercase() != b.nome.to_lowercase() && a.iluminacao != b.iluminacao, "{} e {}", a.nome, b.nome);
            }
        }
    }

    #[test]
    fn quantidade_de_cores_cabe_no_efeito() {
        for p in de_fabrica() {
            let i = &p.iluminacao;
            for (efeito, cores) in i.camadas.iter().map(|c| (c.efeito, &c.cores)).chain([(i.efeito, &i.cores)]) {
                let par = efeitos::parametros(efeito);
                assert!(cores.len() >= par.cores_min, "{}", p.nome);
                // Sem paleta, a cor guardada so existe para a configuracao continuar normalizada.
                assert!(cores.len() <= par.cores_max.max(1), "{}", p.nome);
            }
        }
    }

    #[test]
    fn categorias_equilibradas() {
        let c = categorias();
        assert!(c.iter().all(|(nome, lista)| !nome.is_empty() && (2..=6).contains(&lista.len())));
        assert_eq!(c.iter().map(|(_, l)| l.len()).sum::<usize>(), de_fabrica().len());
        let camadas = de_fabrica().iter().filter(|p| !p.iluminacao.camadas.is_empty()).count();
        assert!(camadas >= 8, "{camadas}");
        // Todo efeito novo aparece em ao menos um preset, sozinho ou em camada.
        for e in &efeitos::TODOS[14..] {
            assert!(de_fabrica().iter().any(|p| p.iluminacao.efeito == *e || p.iluminacao.camadas.iter().any(|c| c.efeito == *e)), "{e:?}");
        }
    }
}
