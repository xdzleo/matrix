// O APP NASCE NA TELA CERTA SEM APARECER NA OUTRA (ver src/nascer.rs). Incluído em barra.cpp: é a mesma DLL.
//
// De fora, o Matrix só sabe da janela depois que ela existe, e um programa que a cria e mostra de uma vez aparecia uns
// milésimos na tela errada. O aviso EM CONTEXTO do Windows (`SetWinEventHook` com WINEVENT_INCONTEXT) chama
// este código na thread que está criando a janela, antes de ela ser mostrada, e só nos processos que o Matrix disse:
// os do app que a pessoa acabou de abrir. Nunca em jogo nem em nada com anti-cheat (quem decide é `nascer.rs`).
//
// Por uns segundos a janela ganha um tratador (subclass) que troca a tela de toda mudança de posição antes de ela
// valer: o programa que restaura o lugar de antes, ou abre maximizado, cai na tela pedida. Depois ele sai sozinho, e na
// hora se a pessoa pega a janela.
#pragma once

struct Vaga {
    volatile LONG pid;
    volatile LONG64 tela;
    volatile LONG64 ate;
};
// Vista por todo processo que carregou esta cópia: é por aqui que o Matrix diz de quem é a vez.
#pragma data_seg(".nascer")
static Vaga vagas[32] = {{0, 0, 0}};
#pragma data_seg()
#pragma comment(linker, "/SECTION:.nascer,RWS")

static const UINT_PTR ID_NASCER = 0x6E61'7363;  // "nasc"
static const UINT DEPOIS_DE_APARECER = 2500;

// Chamada pelo Matrix. `ms` zero devolve a vaga.
extern "C" __declspec(dllexport) BOOL WINAPI MatrixNascerPor(DWORD pid, LONG64 tela, DWORD ms) {
    const LONG64 agora = static_cast<LONG64>(GetTickCount64());
    Vaga* v = nullptr;
    for (auto& x : vagas) if (x.pid == static_cast<LONG>(pid)) v = &x;
    if (!v && ms) for (auto& x : vagas) if (!x.pid || x.ate < agora) { v = &x; break; }
    if (!v) return FALSE;
    InterlockedExchange(&v->pid, 0);
    if (ms) {
        InterlockedExchange64(&v->tela, tela);
        InterlockedExchange64(&v->ate, agora + ms);
        InterlockedExchange(&v->pid, static_cast<LONG>(pid));
    }
    return TRUE;
}

static HMONITOR tela_da_vez(LONG64* ate) {
    const LONG pid = static_cast<LONG>(GetCurrentProcessId());
    for (auto& v : vagas) {
        if (v.pid == pid && v.ate > static_cast<LONG64>(GetTickCount64())) {
            *ate = v.ate;
            return reinterpret_cast<HMONITOR>(static_cast<LONG_PTR>(v.tela));
        }
    }
    return nullptr;
}

struct Nascendo {
    HMONITOR tela;
    LONG64 ate;
    HMODULE modulo;
    bool apareceu;
};

static LONG entre(LONG x, LONG min, LONG max) { return x < min ? min : x > max ? max : x; }

// `r` na tela pedida. false: já está nela, ou não há o que fazer. As medidas são as que ESTE programa vê: quem não sabe
// de escala recebe do Windows as telas já na conta dele.
static bool na_tela_pedida(HWND hwnd, RECT& r, HMONITOR tela) {
    const HMONITOR de = MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST);
    if (de == tela) return false;
    MONITORINFO a{}, b{};
    a.cbSize = b.cbSize = sizeof(a);
    if (!GetMonitorInfoW(de, &a) || !GetMonitorInfoW(tela, &b)) return false;
    // Maximizada passa um pouco da área livre, a moldura escondida; sem borda, cobre a tela toda.
    auto cobre = [&](const RECT& t) { return r.left <= t.left && r.top <= t.top && r.right >= t.right && r.bottom >= t.bottom; };
    const bool tudo = cobre(a.rcMonitor) && !IsZoomed(hwnd);
    if (tudo || IsZoomed(hwnd) || cobre(a.rcWork)) {
        const RECT& x = tudo ? a.rcMonitor : a.rcWork;
        const RECT& y = tudo ? b.rcMonitor : b.rcWork;
        r = {y.left + (r.left - x.left), y.top + (r.top - x.top), y.right + (r.right - x.right), y.bottom + (r.bottom - x.bottom)};
        return true;
    }
    const RECT &x = a.rcWork, &y = b.rcWork;
    const LONG w = min(r.right - r.left, y.right - y.left), h = min(r.bottom - r.top, y.bottom - y.top);
    // No mesmo ponto da folga: o do meio continua no meio, o encostado continua encostado.
    auto ponto = [](LONG p, LONG a0, LONG a1, LONG b0, LONG b1, LONG antes, LONG agora) {
        const LONG folga = (a1 - a0) - antes, nova = (b1 - b0) - agora;
        return folga > 0 ? b0 + MulDiv(entre(p - a0, 0, folga), nova, folga) : b0;
    };
    const LONG left = ponto(r.left, x.left, x.right, y.left, y.right, r.right - r.left, w);
    const LONG top = ponto(r.top, x.top, x.bottom, y.top, y.bottom, r.bottom - r.top, h);
    r = {left, top, left + w, top + h};
    return true;
}

static LRESULT CALLBACK tratador_nascer(HWND hwnd, UINT msg, WPARAM w, LPARAM l, UINT_PTR, DWORD_PTR dado);

static void largar_janela(HWND hwnd, Nascendo* n) {
    KillTimer(hwnd, ID_NASCER);
    RemoveWindowSubclass(hwnd, tratador_nascer, ID_NASCER);
    const HMODULE modulo = n->modulo;
    HeapFree(GetProcessHeap(), 0, n);
    largar_modulo(hwnd, modulo);
}

static LRESULT CALLBACK tratador_nascer(HWND hwnd, UINT msg, WPARAM w, LPARAM l, UINT_PTR, DWORD_PTR dado) {
    Chamada chamada;
    auto* n = reinterpret_cast<Nascendo*>(dado);
    if (msg == WM_WINDOWPOSCHANGING && l) {
        // O programa primeiro: ele também mexe nestes campos.
        const LRESULT r = DefSubclassProc(hwnd, msg, w, l);
        DWORD_PTR ainda = 0;
        if (!GetWindowSubclass(hwnd, tratador_nascer, ID_NASCER, &ainda) || ainda != dado) return r;
        auto* p = reinterpret_cast<WINDOWPOS*>(l);
        if ((p->flags & SWP_SHOWWINDOW) && !n->apareceu) {
            n->apareceu = true;
            SetTimer(hwnd, ID_NASCER, DEPOIS_DE_APARECER, nullptr);
        }
        const bool so_a_ordem = (p->flags & SWP_NOMOVE) && (p->flags & SWP_NOSIZE) && !(p->flags & SWP_SHOWWINDOW);
        RECT a{};
        if (so_a_ordem || (p->flags & SWP_HIDEWINDOW) || !GetWindowRect(hwnd, &a)) return r;
        RECT q;
        q.left = (p->flags & SWP_NOMOVE) ? a.left : p->x;
        q.top = (p->flags & SWP_NOMOVE) ? a.top : p->y;
        q.right = q.left + ((p->flags & SWP_NOSIZE) ? a.right - a.left : p->cx);
        q.bottom = q.top + ((p->flags & SWP_NOSIZE) ? a.bottom - a.top : p->cy);
        // Minimizada, ela fica fora de toda tela de propósito.
        if (q.left <= -30000 || q.right <= q.left || q.bottom <= q.top) return r;
        const LONG larga = q.right - q.left, alta = q.bottom - q.top;
        if (na_tela_pedida(hwnd, q, n->tela)) {
            p->x = q.left;
            p->y = q.top;
            p->flags &= ~SWP_NOMOVE;
            if (q.right - q.left != larga || q.bottom - q.top != alta) {
                p->cx = q.right - q.left;
                p->cy = q.bottom - q.top;
                p->flags &= ~SWP_NOSIZE;
            }
        }
        return r;
    }
    // A pessoa pegou a janela: dali em diante é dela.
    if (msg == WM_ENTERSIZEMOVE || (msg == WM_TIMER && w == ID_NASCER)) {
        largar_janela(hwnd, n);
        if (msg == WM_TIMER) return 0;
    } else if (msg == WM_NCDESTROY) {
        // Sem janela não há como saber quando a thread saiu daqui: o módulo fica.
        KillTimer(hwnd, ID_NASCER);
        RemoveWindowSubclass(hwnd, tratador_nascer, ID_NASCER);
        HeapFree(GetProcessHeap(), 0, n);
    }
    return DefSubclassProc(hwnd, msg, w, l);
}

// Na thread que acabou de criar a janela, com ela ainda escondida.
extern "C" __declspec(dllexport) void CALLBACK MatrixNascerEvento(HWINEVENTHOOK, DWORD qual, HWND hwnd, LONG objeto, LONG filho, DWORD, DWORD) {
    Chamada chamada;
    if (qual != EVENT_OBJECT_CREATE || objeto != OBJID_WINDOW || filho != 0 || !hwnd) return;
    LONG64 ate = 0;
    const HMONITOR tela = tela_da_vez(&ate);
    if (!tela || GetWindowThreadProcessId(hwnd, nullptr) != GetCurrentThreadId()) return;
    const LONG estilo = GetWindowLongW(hwnd, GWL_STYLE), ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
    if ((estilo & WS_CHILD) || ((ex & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE)) && !(ex & WS_EX_APPWINDOW))) return;
    if (GetWindow(hwnd, GW_OWNER) || GetAncestor(hwnd, GA_PARENT) != GetDesktopWindow()) return;
    RECT r{};
    if (!GetWindowRect(hwnd, &r)) return;
    // Sem barra de título, só a que tem tamanho de janela de abertura: as outras são peças do programa.
    if ((estilo & WS_CAPTION) != WS_CAPTION && (r.right - r.left < 200 || r.bottom - r.top < 100)) return;
    auto* n = static_cast<Nascendo*>(HeapAlloc(GetProcessHeap(), HEAP_ZERO_MEMORY, sizeof(Nascendo)));
    if (!n) return;
    *n = {tela, ate, segurar_modulo(), false};
    if (!n->modulo || !SetWindowSubclass(hwnd, tratador_nascer, ID_NASCER, reinterpret_cast<DWORD_PTR>(n))) {
        if (n->modulo) FreeLibrary(n->modulo);
        HeapFree(GetProcessHeap(), 0, n);
        return;
    }
    SetTimer(hwnd, ID_NASCER, 30000, nullptr);
    // Já: quem maximiza em seguida pergunta ao Windows em que tela a janela está.
    if (na_tela_pedida(hwnd, r, tela)) {
        SetWindowPos(hwnd, nullptr, r.left, r.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
    }
}
