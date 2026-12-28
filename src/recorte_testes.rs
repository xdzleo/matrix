use super::*;
use crate::recorte_imagem::{Curva, Placa};
use windows::Win32::Graphics::Direct3D11::*;

fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT { RECT { left, top, right, bottom } }

/// O meio-flutuante mais perto (só para os valores dos testes, todos positivos e normais).
fn meio(v: f32) -> u16 {
    if v <= 0.0 { return 0; }
    let e = v.log2().floor().max(-14.0);
    let b = (v / 2f32.powf(e) - 1.0) * 1024.0;
    ((e as i32 + 15) as u32 * 1024 + b.round().max(0.0) as u32) as u16
}
fn linear(b: u8) -> f32 {
    let v = b as f32 / 255.0;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

unsafe fn placa() -> std::rc::Rc<Placa> {
    let f: IDXGIFactory1 = CreateDXGIFactory1().unwrap();
    std::rc::Rc::new(Placa::nova(&f.EnumAdapters1(0).unwrap()).unwrap())
}

/// Uma foto de mentira: `pinta` diz a cor de cada ponto (sRGB de 8 bits). `branco` > 0: a mesma, em HDR.
unsafe fn foto(p: &std::rc::Rc<Placa>, tela: RECT, branco: f32, pinta: impl Fn(i32, i32) -> [u8; 3]) -> Foto {
    let (w, h) = (tela.right - tela.left, tela.bottom - tela.top);
    let (hdr, mut b) = (branco > 0.0, Vec::<u8>::new());
    for y in 0..h {
        for x in 0..w {
            let c = pinta(x, y);
            if hdr {
                c.iter().map(|v| meio(linear(*v) / branco)).chain([0x3C00]).for_each(|v| b.extend(v.to_le_bytes()));
            } else {
                b.extend([c[2], c[1], c[0], 0]);
            }
        }
    }
    let formato = if hdr { DXGI_FORMAT_R16G16B16A16_FLOAT } else { DXGI_FORMAT_B8G8R8A8_UNORM };
    let mut t = None;
    p.dev.CreateTexture2D(&D3D11_TEXTURE2D_DESC { Width: w as u32, Height: h as u32, MipLevels: 1, ArraySize: 1, Format: formato, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default() },
        Some(&D3D11_SUBRESOURCE_DATA { pSysMem: b.as_ptr().cast(), SysMemPitch: w as u32 * if hdr { 8 } else { 4 }, SysMemSlicePitch: 0 }), Some(&mut t)).unwrap();
    Foto { placa: p.clone(), monitor: Default::default(), tela, textura: t.unwrap(), formato, branco }
}

fn paisagem(x: i32, y: i32) -> [u8; 3] {
    [(x * 7 % 256) as u8, ((x + y) * 3 % 256) as u8, (y * 5 % 256) as u8]
}

#[test]
fn so_win_shift_s_abre_e_congelada_as_teclas_sao_dela() {
    let (s, a, shift, win, volume) = (0x53, 0x41, 0xA0, 0x5B, 0xAF);
    assert_eq!(decidir(s, true, false, false, true, false), Tecla::Abre);
    assert_eq!(decidir(s, true, true, false, true, false), Tecla::Engole, "segurada, não abre de novo");
    assert_eq!(decidir(s, false, true, false, false, false), Tecla::Engole, "a subida é de quem engoliu a descida");
    assert_eq!(decidir(s, true, false, false, false, false), Tecla::Passa, "a letra s, Win+S e Ctrl+Win+Shift+S");
    assert_eq!(decidir(a, true, false, false, true, false), Tecla::Passa);
    for k in [shift, win, volume] { assert_eq!(decidir(k, true, false, true, false, false), Tecla::Passa); }
    assert_eq!(decidir(a, true, false, true, false, false), Tecla::Engole, "congelada, o programa de trás não recebe letras");
    assert_eq!(decidir(0x09, true, false, true, false, true), Tecla::Passa, "Alt+Tab é do Windows");
    assert_eq!(decidir(a, false, false, true, false, false), Tecla::Passa, "apertada antes, solta no programa de trás");
}

#[test]
fn o_controle_anda_escolhe_e_desiste() {
    let mut p = Pad::default();
    let t = Instant::now();
    let b = |botoes: u32, lx: f32| input::Bruto { botoes, lx, ligado: true, ..Default::default() };
    assert_eq!(p.ler(b(bit::A, 0.0), 0.008, t), [Gesto::Confirmar]);
    assert_eq!(p.ler(b(bit::A, 0.0), 0.008, t), [], "segurado, uma vez só");
    assert_eq!(p.ler(b(bit::B | bit::RB, 0.0), 0.008, t), [Gesto::Voltar, Gesto::OutroModo(1)]);
    assert_eq!(p.ler(b(bit::DIREITA, 0.0), 0.008, t), [Gesto::Andar(Direction::Right, 1)]);
    assert_eq!(p.ler(b(bit::DIREITA, 0.0), 0.008, t + Duration::from_millis(100)), []);
    assert_eq!(p.ler(b(bit::DIREITA, 0.0), 0.008, t + Duration::from_millis(400)).len(), 1);
    assert_eq!(p.ler(b(0, 0.1), 0.008, t), [], "a folga do analógico");
    assert_eq!(p.ler(b(0, 1.0), 0.01, t), [Gesto::Deslizar(30, 0)]);
    // Devagar, os pedaços de ponto se somam: ninguém fica preso.
    let andou = (0..100).flat_map(|_| p.ler(b(0, 0.2), 0.008, t)).map(|g| if let Gesto::Deslizar(x, _) = g { x } else { 0 }).sum::<i32>();
    assert!((18..=20).contains(&andou), "{andou}");
}

/// Em 8 bits e em HDR, o que o programa pintou é o que sai, ponto por ponto, com duas telas no meio.
#[test]
fn a_cor_sai_igual_a_da_tela_nas_duas() {
    unsafe {
        let p = placa();
        // O branco do Windows a 200 nits na segunda.
        let fotos = [foto(&p, r(0, 0, 640, 360), 0.0, paisagem), foto(&p, r(-320, 60, 0, 240), 0.4, |x, y| if x < 8 { [x as u8 * 36; 3] } else { paisagem(x, y) })];
        let i = imagem::recortar(&fotos, r(-300, 40, 200, 200)).unwrap();
        assert_eq!((i.w, i.h), (500, 160));
        let (mut erro, mut fora) = (0, 0);
        for y in 0..160 {
            for x in 0..500 {
                let d = ((y * 500 + x) * 4) as usize;
                let (tx, ty) = (x - 300, y + 40);
                let quer = if tx >= 0 { paisagem(tx, ty) } else if ty >= 60 { paisagem(tx + 320, ty - 60) } else { [0; 3] };
                let veio = [i.px[d + 2], i.px[d + 1], i.px[d]];
                let e = (0..3).map(|k| quer[k].abs_diff(veio[k])).max().unwrap();
                erro = erro.max(e);
                fora += usize::from(e > 0);
                assert_eq!(i.px[d + 3], 255);
            }
        }
        assert_eq!((erro, fora), (0, 0), "maior erro e pontos diferentes");
    }
}

#[test]
fn a_luz_acima_do_branco_e_comprimida_sem_mudar_o_tom() {
    let comum = vec![[1.0, 0.5, 0.2]; 5000];
    assert_eq!(Curva::de(comum.iter()), Curva::Exata);
    let mut um_ponto = comum.clone();
    um_ponto[0] = [9.0; 3];
    assert_eq!(Curva::de(um_ponto.iter()), Curva::Exata, "um brilho perdido não escurece o resto");
    let mut jogo = comum.clone();
    jogo[..500].fill([6.0, 3.0, 1.5]);
    let c = Curva::de(jogo.iter());
    assert_eq!(c, Curva::Comprime(6.0));
    assert_eq!(c.aplicar([0.7, 0.3, 0.1]), [0.7, 0.3, 0.1], "a sombra e o meio, exatos");
    let mut antes = 0.0;
    for n in 0..=600 {
        let v = n as f32 / 100.0;
        let s = c.aplicar([v, v / 2.0, v / 4.0]);
        assert!(s[0] >= antes && s[0] <= 1.0, "mais luz nunca fica mais escura");
        assert!(v < 0.01 || (s[1] / s[0] - 0.5).abs() < 1e-3 && (s[2] / s[0] - 0.25).abs() < 1e-3, "o tom fica");
        antes = s[0];
    }
    assert!((antes - 1.0).abs() < 1e-4, "o ponto mais claro é o branco");
}

/// O desenho por cima da foto: dentro da escolha, os pontos são os da foto. `RECORTE_FOTOS`: grava as imagens
/// (de mentira) para se olhar.
#[test]
fn dentro_da_escolha_a_foto_fica_intacta() {
    unsafe {
        let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
        let (p, tinta) = (placa(), Tinta::nova().unwrap());
        let t = Tela { r: r(0, 0, 1920, 1080), escala: 1.25 };
        for (nome, branco) in [("comum", 0.0), ("hdr", 0.4)] {
            let f = foto(&p, t.r, branco, |x, y| if (x / 80 + y / 80) % 2 == 0 { [70, 110, 160] } else { [225, 228, 232] });
            let mut m = Modelo::novo(vec![t], vec![r(200, 300, 900, 800)], (1500, 900));
            let mut cenas = vec![("inicio", cena(&m, 0))];
            m.gesto(Gesto::OutroModo(1));
            m.gesto(Gesto::Mover(500, 500));
            m.gesto(Gesto::Salvar);
            cenas.push(("janela", cena(&m, 0)));
            m.gesto(Gesto::Modo(Modo::Retangulo));
            m.gesto(Gesto::Mover(600, 400));
            m.gesto(Gesto::Confirmar);
            m.gesto(Gesto::Deslizar(500, 300));
            cenas.push(("retangulo", cena(&m, 0)));
            let escolha = m.selecao().unwrap();
            for (qual, c) in cenas {
                let mut d = D3D11_TEXTURE2D_DESC::default();
                f.textura.GetDesc(&mut d);
                d.BindFlags |= D3D11_BIND_RENDER_TARGET.0 as u32;
                let mut alvo = None;
                p.dev.CreateTexture2D(&d, None, Some(&mut alvo)).unwrap();
                let alvo: ID3D11Texture2D = alvo.unwrap();
                let ctx = D2D1CreateDevice(&p.dev.cast::<IDXGIDevice>().unwrap(), None).unwrap().CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE).unwrap();
                ctx.SetUnitMode(D2D1_UNIT_MODE_PIXELS);
                let fundo = ctx.CreateBitmapFromDxgiSurface(&f.textura.cast::<IDXGISurface>().unwrap(), Some(&propriedades(f.formato, D2D1_BITMAP_OPTIONS_NONE))).unwrap();
                let b = ctx.CreateBitmapFromDxgiSurface(&alvo.cast::<IDXGISurface>().unwrap(), Some(&propriedades(f.formato, D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW))).unwrap();
                ctx.SetTarget(&b);
                ctx.BeginDraw();
                pintar(&ctx, &fundo, &c, t, branco, &tinta).unwrap();
                ctx.EndDraw(None, None).unwrap();
                let pintada = Foto { placa: p.clone(), monitor: Default::default(), tela: t.r, textura: alvo, formato: f.formato, branco };
                let i = imagem::recortar(std::slice::from_ref(&pintada), t.r).unwrap();
                if let Some(dir) = std::env::var_os("RECORTE_FOTOS") {
                    std::fs::write(std::path::Path::new(&dir).join(format!("recorte-{nome}-{qual}.png")), imagem::png(&i).unwrap()).unwrap();
                }
                if qual == "retangulo" {
                    // Menos a mira, que está no canto.
                    let dentro = RECT { right: escolha.right - 30, bottom: escolha.bottom - 30, ..escolha };
                    let (a, b) = (imagem::recortar(std::slice::from_ref(&pintada), dentro).unwrap(), imagem::recortar(std::slice::from_ref(&f), dentro).unwrap());
                    assert!(a.px == b.px, "{nome}: a foto mudou dentro da escolha");
                }
            }
        }
    }
}

/// O caminho inteiro numa janela de verdade, com os gestos chegando como mensagens. Só na área separada.
#[test]
fn congela_escolhe_e_solta() {
    if !area_separada() { return; }
    unsafe {
        let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
        let _ = SetProcessDPIAware();
        let mut tempos = Vec::new();
        for volta in 0..6 {
            let p = placa();
            let branco = if volta % 2 == 0 { 0.0 } else { 0.4 };
            let fotos = vec![foto(&p, r(0, 0, 1280, 720), branco, paisagem), foto(&p, r(1280, 0, 1920, 480), 0.0, paisagem)];
            let mao = std::thread::spawn(|| {
                let ate = Instant::now() + Duration::from_secs(10);
                while JANELA.load(Ordering::Acquire) == 0 { assert!(Instant::now() < ate); std::thread::sleep(Duration::from_millis(2)); }
                let h = HWND(JANELA.load(Ordering::Acquire) as *mut _);
                assert!(IsWindowVisible(h).as_bool());
                let mut c = RECT::default();
                let _ = GetWindowRect(h, &mut c);
                let em = |x: i32, y: i32| LPARAM(((y - c.top) << 16 | (x - c.left) & 0xFFFF) as isize);
                for (msg, x, y) in [(WM_MOUSEMOVE, 90, 300), (WM_LBUTTONDOWN, 100, 300), (WM_MOUSEMOVE, 700, 400), (WM_LBUTTONUP, 1599, 449)] {
                    let _ = PostMessageW(h, msg, WPARAM(0), em(x, y));
                    std::thread::sleep(Duration::from_millis(20));
                }
            });
            let t = Instant::now();
            let (i, salvar) = escolher_em(fotos, Vec::new(), t).unwrap().expect("um recorte");
            tempos.push(DEMOROU.load(Ordering::Relaxed) as f64 / 1e3);
            mao.join().unwrap();
            assert!((i.w, i.h, salvar) == (1500, 150, false));
            for (x, y) in [(0, 0), (1179, 149), (1180, 0), (1499, 149)] {
                let d = (y * 1500 + x) * 4;
                let (tx, ty) = (x as i32 + 100, y as i32 + 300);
                let quer = paisagem(if tx < 1280 { tx } else { tx - 1280 }, ty);
                assert_eq!([i.px[d + 2], i.px[d + 1], i.px[d]], quer, "{x},{y}");
            }
            assert_eq!(JANELA.load(Ordering::Acquire), 0);
        }
        tempos.sort_by(f64::total_cmp);
        println!("duas janelas criadas, pintadas e à vista: mediana {:.1} ms, pior {:.1} ms", tempos[tempos.len() / 2], tempos[tempos.len() - 1]);
    }
}

/// Quanto leva a foto da tela de verdade. Nada é guardado nem aparece. `cargo test mede_a_foto -- --ignored`.
#[test]
#[ignore = "fotografa a tela de verdade, sem guardar"]
fn mede_a_foto() {
    unsafe {
        let _ = SetProcessDPIAware();
        let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
        let (mut placas, mut foto, mut tinta, mut janelas) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for n in 0..20 {
            let t = Instant::now();
            let p = imagem::preparar().expect("as placas");
            placas.push(t.elapsed().as_secs_f64() * 1e3);
            let t = Instant::now();
            let f = imagem::fotografar(&p).expect("a foto");
            let a = t.elapsed().as_secs_f64() * 1e3;
            // A placa terminou a cópia: um ponto dela já se lê, e não é uma tela vazia.
            let tela = f[0].tela;
            let i = imagem::recortar(&f[..1], RECT { top: tela.top + (tela.bottom - tela.top) / 2, bottom: tela.top + (tela.bottom - tela.top) / 2 + 1, ..tela }).unwrap();
            let vazia = i.px.chunks_exact(4).all(|c| c[..3] == [0; 3]);
            let t = Instant::now();
            let j = janelas_a_vista().len();
            let b = t.elapsed().as_secs_f64() * 1e3;
            let t = Instant::now();
            let _tinta = Tinta::nova().unwrap();
            if n == 0 {
                println!("{} telas: {:?}; {j} janelas; primeira vez {a:.1} ms", f.len(), f.iter().map(|f| (f.tela.right - f.tela.left, f.tela.bottom - f.tela.top, f.formato.0, f.branco)).collect::<Vec<_>>());
            }
            if vazia { println!("volta {n}: a linha do meio veio toda preta"); }
            foto.push(a);
            janelas.push(b);
            tinta.push(t.elapsed().as_secs_f64() * 1e3);
            drop(f);
            std::thread::sleep(Duration::from_millis(50));
        }
        for (n, v) in [("abrir a placa (antes do S)", &mut placas), ("a foto", &mut foto), ("a lista de janelas", &mut janelas), ("as letras", &mut tinta)] {
            v.sort_by(f64::total_cmp);
            println!("{n}: mediana {:.1} ms, pior {:.1} ms", v[v.len() / 2], v[v.len() - 1]);
        }
    }
}

/// Vai e volta pela área de transferência. Só fora da sessão da pessoa (pelo ssh): a dela não é tocada.
#[test]
#[ignore = "usa a área de transferência; roda só pelo ssh"]
fn a_area_de_transferencia_recebe_os_dois_formatos() {
    use windows::Win32::System::{DataExchange::*, Memory::*};
    unsafe {
        let mut sessao = 1;
        windows::Win32::System::RemoteDesktop::ProcessIdToSessionId(std::process::id(), &mut sessao).unwrap();
        assert_eq!(sessao, 0, "esta área de transferência é da pessoa");
        let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
        for (w, h) in [(3u32, 2u32), (3840, 2160)] {
            let i = imagem::Imagem { w, h, px: (0..w * h).flat_map(|n| [n as u8, (n >> 8) as u8, (n >> 16) as u8, 255]).collect() };
            let t = Instant::now();
            let png = imagem::png(&i).unwrap();
            let a = t.elapsed();
            imagem::para_a_area(HWND::default(), &i, &png).unwrap();
            println!("{w}x{h}: PNG de {} KB em {a:.0?}, com a área {:.0?}", png.len() / 1024, t.elapsed());
            OpenClipboard(None).unwrap();
            let ler = |f: u32| { let g = HGLOBAL(GetClipboardData(f).unwrap().0); let p = GlobalLock(g) as *const u8; let v = std::slice::from_raw_parts(p, GlobalSize(g)).to_vec(); let _ = GlobalUnlock(g); v };
            let dib = ler(8);
            assert_eq!(&dib[40..44], &i.px[((h - 1) * w * 4) as usize..][..4], "de baixo para cima");
            assert!(ler(RegisterClipboardFormatW(w!("PNG"))).starts_with(&png));
            assert!(IsClipboardFormatAvailable(2).is_ok(), "o Windows faz o CF_BITMAP sozinho");
            EmptyClipboard().unwrap();
            CloseClipboard().unwrap();
        }
    }
}
