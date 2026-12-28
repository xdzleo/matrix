// Test: an overlay that behaves as Steam's does, against `virtual_fullscreen.h`. No window, no real GPU.
// laco.exe <scene>: 0 no overlay; 1 hooks DXGI before us and our function after; 2 the same, but DXGI
// after us; 3 only our function; 4 like 1 with a second overlay on top of DXGI's; 5 a new swap chain read by
// the overlay when it is made (a stranger in the table costs it its "original", for good); 6 a swap chain
// that was already running, on another thread. Exit 0: every frame
// went out exactly once and every overlay drew it exactly once (the first frame may repeat).
#define OVERLAY_IS_THE_GAME
#include "protocol.h"
#include <atomic>
#include <thread>
#include <string>
#include <type_traits>
#include <cstdio>
static VitrineBackground* state = nullptr;
static decltype(&ShowWindow) real_show = nullptr;
static decltype(&GetForegroundWindow) real_foreground = &GetForegroundWindow;
static LONG asked() { return 0; }
static bool menu_flag() { return false; }
#include "quiet.h"
#include "virtual_fullscreen.h"
static bool virtual_wanted() { return false; }

static SwapPresentFn steam_original, other_original;
static int steam_calls = 0, other_calls = 0;
static HRESULT STDMETHODCALLTYPE steam(IDXGISwapChain* swap, UINT interval, UINT flags) { ++steam_calls; return steam_original(swap, interval, flags); }
static HRESULT STDMETHODCALLTYPE other(IDXGISwapChain* swap, UINT interval, UINT flags) { ++other_calls; return other_original(swap, interval, flags); }
// One "original" for everything it hooks: the last one wins, as in the real one.
static bool steam_hooks(void* code) {
    void* original = nullptr;
    if (MH_CreateHook(code, reinterpret_cast<void*>(steam), &original) != MH_OK) return false;
    steam_original = reinterpret_cast<SwapPresentFn>(original);
    return MH_EnableHook(code) == MH_OK;
}
static void* steam_knows = nullptr;
static void steam_reads(IDXGISwapChain* swap) { if ((*reinterpret_cast<void***>(swap))[8] != steam_knows) steam_original = nullptr; }
static bool ours_inside(IDXGISwapChain* swap) { return *reinterpret_cast<void***>(swap) == own_table; }
int wmain(int argc, wchar_t** argv) {
    int scene = argc > 1 ? _wtoi(argv[1]) : 0;
    ID3D11Device* device = nullptr; IDXGIDevice* dxgi = nullptr; IDXGIAdapter* adapter = nullptr; IDXGIFactory2* factory = nullptr; IDXGISwapChain1* swap = nullptr;
    auto module = LoadLibraryW(L"d3d11.dll");
    auto create = reinterpret_cast<PFN_D3D11_CREATE_DEVICE>(GetProcAddress(module, "D3D11CreateDevice"));
    DXGI_SWAP_CHAIN_DESC1 desc{}; desc.Width = desc.Height = 8; desc.Format = DXGI_FORMAT_B8G8R8A8_UNORM; desc.SampleDesc.Count = 1;
    desc.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT; desc.BufferCount = 2; desc.SwapEffect = DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL;
    if (FAILED(create(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, D3D11_CREATE_DEVICE_BGRA_SUPPORT, nullptr, 0, D3D11_SDK_VERSION, &device, nullptr, nullptr))
        || FAILED(device->QueryInterface(&dxgi)) || FAILED(dxgi->GetAdapter(&adapter)) || FAILED(adapter->GetParent(IID_PPV_ARGS(&factory)))
        || FAILED(factory->CreateSwapChainForComposition(device, &desc, nullptr, &swap)) || MH_Initialize() != MH_OK) return 10;
    auto table = *reinterpret_cast<void***>(swap); auto system = table[8];
    if ((scene == 1 || scene >= 4) && !steam_hooks(system)) return 11;
    static SwapTable found{}; if (!find_swap_table(&found)) return 27;
    found.ready = 1; known_table = &found;
    if (reinterpret_cast<BYTE*>(system_dxgi()) + found.place != reinterpret_cast<BYTE*>(table)) return 28;
    swap_hooks();
    // The class's table stays as the system wrote it; ours is ready, private methods included.
    if (!swap_present || !swap_present1 || !swap_buffer || !class_table || table[8] != system || own_table[8] != reinterpret_cast<void*>(&quiet_present)) return 12;
    for (int i = -TABLE_BEFORE; i < 64; ++i) if (i != PRESENT && i != PRESENT1 && own_table[i] != table[i]) return 12;
    if (scene == 5) {
        steam_knows = system;
        int before = 0;
        for (int chain = 0; chain < 3; ++chain) {
            IDXGISwapChain1* made = nullptr; ID3D11Texture2D* buffer = nullptr;
            if (FAILED(factory->CreateSwapChainForComposition(device, &desc, nullptr, &made))) return 20;
            steam_reads(made);
            if (ours_inside(made) || FAILED(made->GetBuffer(0, IID_PPV_ARGS(&buffer))) || !ours_inside(made)) return 21;
            buffer->Release();
            for (int i = 0; i < 50; ++i) if (!steam_original || FAILED(made->Present(0, 0))) return 22;
            if (steam_calls - before != 50) return 23;
            before = steam_calls;
            if (made->Release() != 0) return 24;
        }
        printf("scene 5: 3 swap chains, steam %d, adopted %u\n", steam_calls, adopted.load());
        return adopted.load() == 3 ? 0 : 25;
    }
    if (scene == 6) {
        std::atomic<bool> stop{false}; std::atomic<int> frames{0}, failed{0};
        std::thread game([&] { while (!stop.load()) { if (FAILED(swap->Present(0, 0))) ++failed; ++frames; Sleep(1); } });
        Sleep(50);
        find_running(1000, false);
        bool early = ours_inside(swap);
        find_running(1000, true);
        for (int i = 0; i < 100 && !ours_inside(swap); ++i) Sleep(1);
        bool inside = ours_inside(swap), clean = table[8] == system && table[22] == reinterpret_cast<void*>(swap_present1);
        Sleep(200); stop.store(true); game.join();
        UINT sent = 0; swap->GetLastPresentCount(&sent);
        printf("scene 6: %d frames, steam %d, sent %u, inside %d, clean %d\n", frames.load(), steam_calls, sent, inside, clean);
        return !early && inside && clean && !failed.load() && int(sent) == frames.load() && steam_calls == frames.load() ? 0 : 26;
    }
    // The others are about the moment ours can be seen there.
    show_in_class(true);
    if (table[8] != reinterpret_cast<void*>(&quiet_present)) return 12;
    if (scene == 2 && !steam_hooks(system)) return 13;
    if (scene && !steam_hooks(table[8])) return 14;
    // The second overlay writes its jump over whatever is at the start of DXGI's by now.
    if (scene == 4) {
        MH_DisableHook(system); auto dxgi_only = steam_original; MH_RemoveHook(system); steam_original = dxgi_only;
        void* original = nullptr;
        if (MH_CreateHook(system, reinterpret_cast<void*>(other), &original) != MH_OK || MH_EnableHook(system) != MH_OK) return 15;
        other_original = reinterpret_cast<SwapPresentFn>(original);
    }
    constexpr int FRAMES = 300;
    for (int i = 0; i < FRAMES; ++i) if (FAILED(swap->Present(0, 0))) return 16;
    UINT out = 0; swap->GetLastPresentCount(&out);
    DXGI_PRESENT_PARAMETERS none{}; HRESULT one = swap->Present1(0, 0, &none);
    printf("scene %d: %u frames, steam %d, other %d, Present1 %08lx\n", scene, out, steam_calls, other_calls, static_cast<unsigned long>(one));
    if (out != FRAMES || FAILED(one)) return 17;
    if (scene && (steam_calls < FRAMES || steam_calls > FRAMES + 1)) return 18;
    if (scene == 4 && other_calls != FRAMES) return 19;
    return 0;
}
