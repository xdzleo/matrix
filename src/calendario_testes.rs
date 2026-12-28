//! As contas dos dias são conferidas com as do próprio Windows; o painel só abre na área separada.
use super::*;
use crate::painel_prova::{bombear, foto, gasto, medida, memoria};

fn d(ano: i32, mes: i32, dia: i32) -> Data {
    Data { ano, mes, dia }
}

#[test]
fn os_dias_sao_os_do_windows() {
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime};
    let (primeiro, ultimo) = (d(1601, 1, 1).numero(), d(9999, 12, 31).numero());
    // Um passo primo: em cada ano caem dias diferentes.
    let mut n = primeiro;
    while n <= ultimo {
        let v = Data::do_numero(n);
        assert_eq!(v.numero(), n, "{v:?}");
        let s = SYSTEMTIME { wYear: v.ano as u16, wMonth: v.mes as u16, wDay: v.dia as u16, ..Default::default() };
        let (mut f, mut volta) = (FILETIME::default(), SYSTEMTIME::default());
        unsafe {
            SystemTimeToFileTime(&s, &mut f).unwrap();
            FileTimeToSystemTime(&f, &mut volta).unwrap();
        }
        let dias = (((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) / 864_000_000_000) as i32;
        assert_eq!(dias, n - primeiro, "{v:?}");
        // O domingo do Windows é 0; o nosso é 6.
        assert_eq!((volta.wDayOfWeek as i32 + 6) % 7, v.na_semana(), "{v:?}");
        n += 97;
    }
    assert_eq!(d(2026, 12, 28).por_extenso(), "Segunda-feira, 28 de dezembro de 2026");
}

#[test]
fn os_meses_e_os_anos_andam() {
    assert_eq!(d(2027, 1, 31).meses(1), d(2027, 2, 28));
    assert_eq!(d(2028, 1, 31).meses(1), d(2028, 2, 29));
    assert_eq!(d(2026, 12, 28).meses(1), d(2027, 1, 28));
    assert_eq!(d(2026, 1, 28).meses(-1), d(2025, 12, 28));
    assert_eq!(d(2028, 2, 29).meses(-12), d(2027, 2, 28));
    assert_eq!((dias_no_mes(1900, 2), dias_no_mes(2000, 2), dias_no_mes(2026, 4)), (28, 29, 30));
    assert_eq!(d(2026, 12, 31).dias(1), d(2027, 1, 1));
    // Nas pontas, fica onde está.
    assert_eq!((d(1601, 1, 5).meses(-1), d(9999, 12, 5).meses(1)), (d(1601, 1, 5), d(9999, 12, 5)));
    assert_eq!((d(1601, 1, 1).dias(-1), d(9999, 12, 31).dias(1)), (d(1601, 1, 1), d(9999, 12, 31)));
}

#[test]
fn a_grade_comeca_no_dia_da_regiao() {
    // Dezembro de 2026 começa numa terça.
    assert_eq!(comeco(d(2026, 12, 28), 0), d(2026, 11, 30), "a semana na segunda");
    assert_eq!(comeco(d(2026, 12, 28), 6), d(2026, 11, 29), "no domingo");
    assert_eq!(comeco(d(2026, 12, 28), 1), d(2026, 12, 1), "o mês já começa nele");
    for primeiro in 0..7 {
        for mes in 1..=12 {
            let de = comeco(d(2026, mes, 1), primeiro);
            assert_eq!(de.na_semana(), primeiro);
            let um = d(2026, mes, 1).numero() - de.numero();
            assert!((0..7).contains(&um) && um + dias_no_mes(2026, mes) <= 42, "o mês cabe na grade");
        }
    }
    assert!((0..7).contains(&primeiro_da_semana()));
}

/// `python -I scripts/area-separada.py saida.txt <teste>.exe --ignored --exact calendario::tests::o_calendario_de_verdade --nocapture`
/// Com `MATRIX_FOTOS`, guarda as fotos naquela pasta.
#[test]
#[ignore = "só na área de trabalho separada"]
fn o_calendario_de_verdade() {
    use crate::barra_console as barra;
    use crate::input::{Direction, Kind};
    assert!(std::env::var_os("MATRIX_AREA_SEPARADA").is_some(), "rode por scripts/area-separada.py");
    let fotos = std::env::var_os("MATRIX_FOTOS").map(std::path::PathBuf::from);
    let fotografar = |nome: &str| {
        if let Some(f) = &fotos {
            let (raiz, janela) = com(|p| (p.c.raiz.clone(), p.c.janela)).unwrap();
            eprintln!("foto {nome}: {:?}", unsafe { foto(&raiz, janela, &f.join(nome)) });
        }
    };
    unsafe {
        crate::covers::init_com();
        let tela = windows::Win32::Graphics::Gdi::MonitorFromWindow(GetDesktopWindow(), windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTOPRIMARY);
        barra::atualizar(tela, true, false);
        bombear(500);
        let id = tela.0 as isize;
        let ancora = || barra::ancora_do_relogio(id).expect("a barra é de vidro, com o relógio");
        // O clique no relógio da barra vira o pedido; o botão direito, não.
        let a = ancora();
        let no_relogio = LPARAM((a.botao - a.faixa.left) as isize | ((a.faixa.bottom - a.faixa.top) as isize / 2) << 16);
        for m in [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP] {
            SendMessageW(HWND(a.barra as *mut _), m, WPARAM(0), no_relogio);
        }
        assert_eq!(barra::cliques(), [barra::Acao::Calendario(id)]);
        bombear(1000);
        let parado = |s: u64| {
            let (g, t) = (gasto(), Instant::now());
            bombear(s * 1000);
            (gasto() - g) / t.elapsed().as_secs_f64()
        };
        eprintln!("antes de abrir: {:.2} ms de processador por segundo, {:.1} MB", parado(6), memoria());

        let t = Instant::now();
        assert!(super::abrir(ancora()));
        eprintln!("abrir: {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
        let h = com(|p| p.c.hwnd).unwrap();
        assert!(aberto() && e_ele(h.0 as usize) && IsWindowVisible(h).as_bool());
        com(|p| p.hoje = d(2026, 12, 28));
        com(|p| p.ir(d(2026, 12, 28)));
        bombear(600);
        fotografar("c1-mes.bmp");
        let visto = || com(|p| p.visto).unwrap();

        // O controle: dias, meses e anos.
        entrada(Kind::Move(Direction::Right));
        assert_eq!(visto(), d(2026, 12, 29));
        (0..3).for_each(|_| entrada(Kind::Move(Direction::Right)));
        assert_eq!(visto(), d(2027, 1, 1), "o dia passa para o mês seguinte");
        entrada(Kind::Move(Direction::Up));
        entrada(Kind::TabNext);
        assert_eq!(visto(), d(2027, 1, 25));
        entrada(Kind::FilterNext);
        assert_eq!(visto(), d(2028, 1, 25));
        bombear(500);
        fotografar("c2-controle.bmp");
        entrada(Kind::Accept);
        assert_eq!(visto(), d(2026, 12, 28));

        // O mouse: as setas, a roda, um dia do mês vizinho e o hoje.
        let clicar = |o: Onde| {
            let onde = com(|p| { let (l, r) = (p.lugar(), p.quadro(o)); LPARAM((l.x + r.cx()) as isize | ((l.y + r.cy()) as isize) << 16) }).unwrap();
            for m in [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP] {
                SendMessageW(h, m, WPARAM(0), onde);
            }
        };
        clicar(Onde::Anda(1));
        assert_eq!(visto(), d(2027, 1, 28));
        clicar(Onde::Anda(-12));
        assert_eq!(visto(), d(2026, 1, 28));
        clicar(Onde::Hoje);
        clicar(Onde::Dia(41));
        assert_eq!((visto().ano, visto().mes), (2027, 1), "o último lugar da grade já é janeiro");
        SendMessageW(h, WM_MOUSEWHEEL, WPARAM((120u16 as usize) << 16), LPARAM(0));
        assert_eq!((visto().ano, visto().mes), (2026, 12));

        // Quanto custa.
        bombear(500);
        eprintln!("aberto e parado: {:.2} ms de processador por segundo, {:.1} MB", parado(6), memoria());
        medida("um passo do controle", (0..60).map(|i| { let t = Instant::now(); entrada(if i < 30 { Kind::Move(Direction::Down) } else { Kind::Move(Direction::Up) }); t.elapsed().as_secs_f64() * 1e3 }).collect());
        medida("outro mês", (0..40).map(|_| { let t = Instant::now(); entrada(Kind::TabNext); t.elapsed().as_secs_f64() * 1e3 }).collect());

        entrada(Kind::Back);
        assert!(!aberto());
        bombear(2200);
        assert!(!IsWindow(h).as_bool() && com(|_| ()).is_none(), "a janela e o painel se foram");
        eprintln!("fechado: {:.2} ms de processador por segundo, {:.1} MB", parado(6), memoria());
        medida("abrir de novo", (0..20).map(|i| { let t = Instant::now(); assert!(super::abrir(ancora())); let v = t.elapsed().as_secs_f64() * 1e3; bombear(if i % 2 == 0 { 30 } else { 300 }); super::fechar(); bombear(if i % 3 == 0 { 20 } else { 300 }); v }).collect());
        // Perder a frente fecha.
        super::abrir(ancora());
        bombear(200);
        SendMessageW(com(|p| p.c.hwnd).unwrap(), WM_ACTIVATE, WPARAM(WA_INACTIVE as usize), LPARAM(0));
        assert!(!aberto());
        bombear(2200);
        eprintln!("no fim: {:.1} MB", memoria());
        destruir();
        barra::destruir();
    }
}
