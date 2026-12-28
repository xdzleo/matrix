// WHERE DXGI KEEPS THE METHODS OF ITS SWAP CHAINS. It takes a swap chain to know, and making one inside
// the game wakes whatever lives there: ReShade loaded every add-on for our probe and unloaded them when
// it was gone, with their hooks still in place, and the game died before its first window (Sekiro,
// 28/12/2026). The helper makes it in its own process; the place in the file is the same for all.
#pragma once
#include "protocol.h"
#include <d3d11.h>
#include <dxgi1_2.h>
#include <string>

struct SwapTable { volatile LONG ready; DWORD stamp, size, place; };
inline void table_name(wchar_t (&name)[100], DWORD pid, uint64_t born) {
    swprintf_s(name, L"Local\\Vitrine.Tabela.%lu.%llu", pid, static_cast<unsigned long long>(born));
}
// The system's own: a mod may have a dxgi.dll of its own beside the game.
inline HMODULE system_dxgi() {
    wchar_t folder[MAX_PATH]{}; GetSystemDirectoryW(folder, MAX_PATH);
    auto module = GetModuleHandleW((std::wstring(folder) + L"\\dxgi.dll").c_str());
    // In a 32-bit process the path is known as System32 or as SysWOW64.
    if (!module && GetSystemWow64DirectoryW(folder, MAX_PATH)) module = GetModuleHandleW((std::wstring(folder) + L"\\dxgi.dll").c_str());
    return module;
}
inline const IMAGE_NT_HEADERS* image_of(HMODULE module) {
    auto base = reinterpret_cast<const BYTE*>(module);
    return reinterpret_cast<const IMAGE_NT_HEADERS*>(base + reinterpret_cast<const IMAGE_DOS_HEADER*>(base)->e_lfanew);
}
// On the software device and with no window: nothing appears, and the graphics card is not used.
inline bool find_swap_table(SwapTable* out) {
    wchar_t folder[MAX_PATH]{}; GetSystemDirectoryW(folder, MAX_PATH);
    auto module = LoadLibraryW((std::wstring(folder) + L"\\d3d11.dll").c_str());
    auto create = module ? reinterpret_cast<PFN_D3D11_CREATE_DEVICE>(GetProcAddress(module, "D3D11CreateDevice")) : nullptr;
    ID3D11Device* device = nullptr; IDXGIDevice* dxgi = nullptr; IDXGIAdapter* adapter = nullptr; IDXGIFactory2* factory = nullptr; IDXGISwapChain1* swap = nullptr;
    if (!create || FAILED(create(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, D3D11_CREATE_DEVICE_BGRA_SUPPORT, nullptr, 0, D3D11_SDK_VERSION, &device, nullptr, nullptr))) return false;
    DXGI_SWAP_CHAIN_DESC1 desc{}; desc.Width = desc.Height = 8; desc.Format = DXGI_FORMAT_B8G8R8A8_UNORM; desc.SampleDesc.Count = 1;
    desc.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT; desc.BufferCount = 2; desc.SwapEffect = DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL;
    bool found = false;
    if (SUCCEEDED(device->QueryInterface(&dxgi)) && SUCCEEDED(dxgi->GetAdapter(&adapter)) && SUCCEEDED(adapter->GetParent(IID_PPV_ARGS(&factory)))
        && SUCCEEDED(factory->CreateSwapChainForComposition(device, &desc, nullptr, &swap)) && swap) {
        if (auto system = system_dxgi()) {
            auto image = image_of(system);
            auto place = *reinterpret_cast<uintptr_t*>(swap) - reinterpret_cast<uintptr_t>(system);
            if (place < image->OptionalHeader.SizeOfImage) {
                out->stamp = image->FileHeader.TimeDateStamp; out->size = image->OptionalHeader.SizeOfImage; out->place = static_cast<DWORD>(place);
                found = true;
            }
        }
        swap->Release();
    }
    if (factory) factory->Release(); if (adapter) adapter->Release(); if (dxgi) dxgi->Release();
    device->Release();
    return found;
}
