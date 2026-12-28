// EXCLUSIVE FULLSCREEN THAT CANNOT BE LOST. DXGI drops it as soon as any opaque window covers
// the game (measured, D3D11, copy and flip models), whatever the game believes about its focus.
// A game that still thinks it is in front asks for it again, gets it, loses it again: the
// screen flashes for as long as the menu is open. From the first menu on, the request is
// answered here: the window covers the monitor without borders and DXGI is never asked, so
// the menu, this one and all the next, goes over the game with nothing to lose.
//
// THE MONITOR ONLY BLINKS WHEN THE REAL MODE IS ENTERED OR LEFT (its signal stops: measured, and
// with HDR it takes the monitor a second or more to come back). So the way to never blink is to
// be here before the first request. A game that was faster is taken out at once, while the
// monitor is still coming back from the game's own switch.
#pragma once
#include <dxgi1_2.h>
#include <d3d11.h>
#include <intrin.h>
#include "bare.h"
#include "swap_table.h"

static bool virtual_wanted();
using SwapSetFn = HRESULT (STDMETHODCALLTYPE*)(IDXGISwapChain*, BOOL, IDXGIOutput*);
using SwapGetFn = HRESULT (STDMETHODCALLTYPE*)(IDXGISwapChain*, BOOL*, IDXGIOutput**);
using SwapDescFn = HRESULT (STDMETHODCALLTYPE*)(IDXGISwapChain*, DXGI_SWAP_CHAIN_DESC*);
using SwapTargetFn = HRESULT (STDMETHODCALLTYPE*)(IDXGISwapChain*, const DXGI_MODE_DESC*);
using SwapFullDescFn = HRESULT (STDMETHODCALLTYPE*)(IDXGISwapChain1*, DXGI_SWAP_CHAIN_FULLSCREEN_DESC*);
static SwapSetFn swap_set; static SwapGetFn swap_get; static SwapDescFn swap_desc;
static SwapTargetFn swap_target; static SwapFullDescFn swap_full_desc;
using SwapPresentFn = HRESULT (STDMETHODCALLTYPE*)(IDXGISwapChain*, UINT, UINT);
using SwapPresent1Fn = HRESULT (STDMETHODCALLTYPE*)(IDXGISwapChain1*, UINT, UINT, const DXGI_PRESENT_PARAMETERS*);
static SwapPresentFn swap_present; static SwapPresent1Fn swap_present1;
using SwapBufferFn = HRESULT (STDMETHODCALLTYPE*)(IDXGISwapChain*, UINT, REFIID, void**);
static SwapBufferFn swap_buffer;
// The game is in the real exclusive mode right now: the dashboard waits before covering it.
static std::atomic<bool> really_exclusive{false};
// It asked for fullscreen, whoever answered.
static std::atomic<bool> asked_fullscreen{false};
static ULONGLONG arrived = 0;
static bool just_arrived() { return (asked() & 8) && GetTickCount64() - arrived < 2500; }
// Kept in the swap chain itself, so it dies with it.
struct Virtual { BOOL on; LONG style, ex; RECT rect; };
static const GUID VIRTUAL_ID = {0x5a7e6f0c, 0x91d3, 0x4b52, {0x9c, 0x1e, 0x56, 0x49, 0x54, 0x52, 0x49, 0x4e}};
static Virtual virtual_of(IDXGISwapChain* swap) {
    Virtual v{}; UINT size = sizeof(v);
    if (FAILED(swap->GetPrivateData(VIRTUAL_ID, &size, &v)) || size != sizeof(v)) v = {};
    return v;
}
static HWND swap_window(IDXGISwapChain* swap) {
    DXGI_SWAP_CHAIN_DESC desc{};
    return SUCCEEDED(swap_desc(swap, &desc)) ? desc.OutputWindow : nullptr;
}
static bool cover(HWND window, IDXGIOutput* target, bool above) {
    DXGI_OUTPUT_DESC output{}; MONITORINFO info{sizeof(info)}; RECT to{};
    if (target && SUCCEEDED(target->GetDesc(&output)) && output.AttachedToDesktop) to = output.DesktopCoordinates;
    else if (GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &info)) to = info.rcMonitor;
    else return false;
    auto style = (GetWindowLongW(window, GWL_STYLE) & ~(WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_MINIMIZE | WS_MAXIMIZE)) | WS_POPUP | WS_VISIBLE;
    auto ex = GetWindowLongW(window, GWL_EXSTYLE) & ~(WS_EX_DLGMODALFRAME | WS_EX_WINDOWEDGE | WS_EX_CLIENTEDGE | WS_EX_STATICEDGE);
    if (IsIconic(window)) (real_show ? real_show : ShowWindow)(window, SW_SHOWNOACTIVATE);
    SetWindowLongW(window, GWL_STYLE, style); SetWindowLongW(window, GWL_EXSTYLE, ex);
    // Never "always on top": the dashboard's place is above it. Never activated: whoever has
    // the focus keeps it. `above`: over the other normal windows, while the game is still the
    // one in front; DXGI may give it back under them, and the dashboard's old picture showed.
    bool lower = (ex & WS_EX_TOPMOST) != 0;
    if (lower) SetWindowPos(window, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
    return SetWindowPos(window, HWND_TOP, to.left, to.top, to.right - to.left, to.bottom - to.top,
        SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_NOOWNERZORDER | (above ? 0 : SWP_NOZORDER)) != 0;
}
/* OUR `Present` IS IN THE GAME'S SWAP CHAIN, NOT IN THE CLASS'S TABLE. Steam's overlay reads that table
 * every time a swap chain is made. Finding a stranger there it sets its only "original" to zero and starts
 * to hook the stranger; a frame that goes out meanwhile jumps to zero (Hades and Sekiro died on the first
 * frame, 28/12/2026: read in the dump and in the overlay's own code). An object gets a copy of the table,
 * with ours in it, after whoever made it has it in hand; new ones are born with the untouched table. */
static constexpr int TABLE_BEFORE = 4, TABLE_SPAN = 256, TABLE_METHODS = 41, PRESENT = 8, PRESENT1 = 22;
static void* own_store[TABLE_BEFORE + TABLE_SPAN];
static void** const own_table = own_store + TABLE_BEFORE;
static void** class_table = nullptr;
static std::atomic<unsigned> adopted{0};
static HMODULE module_of(const void* address) {
    HMODULE module{};
    return GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, static_cast<LPCWSTR>(address), &module) ? module : nullptr;
}
// The system and the overlays touch a swap chain before its owner sees it: too early.
static bool not_the_owner(const void* caller) {
    auto module = module_of(caller);
    if (!module) return false;
    if (module == system_dxgi()) return true;
    for (auto name : {L"d3d11.dll", L"d3d12.dll", L"D3D12Core.dll", L"d3d10.dll", L"d3d10_1.dll", L"d3d10core.dll", L"d3d11on12.dll"})
        if (module == GetModuleHandleW(name)) return true;
#ifndef OVERLAY_IS_THE_GAME // the test has everything in one module
    for (auto slot : {PRESENT, PRESENT1}) if (module == module_of(follow(class_table[slot]))) return true;
#endif
    return false;
}
static void adopt(IDXGISwapChain* swap, const void* caller) {
    if (!class_table || *reinterpret_cast<void***>(swap) != class_table || (caller && not_the_owner(caller))) return;
    if (InterlockedCompareExchangePointer(reinterpret_cast<void**>(swap), own_table, class_table) == class_table) ++adopted;
}
static HRESULT STDMETHODCALLTYPE quiet_swap_buffer(IDXGISwapChain* swap, UINT index, REFIID iid, void** out) {
    adopt(swap, _ReturnAddress());
    return swap_buffer(swap, index, iid, out);
}
static HRESULT STDMETHODCALLTYPE quiet_swap_set(IDXGISwapChain* swap, BOOL full, IDXGIOutput* target) {
    adopt(swap, _ReturnAddress());
    auto v = virtual_of(swap); auto window = swap_window(swap);
    if (full) asked_fullscreen.store(true);
    if (full && virtual_wanted() && window) {
        BOOL real = FALSE; swap_get(swap, &real, nullptr);
        if (real) return swap_set(swap, full, target); // it still has the real one: DXGI knows best
        if (!v.on) { v.style = GetWindowLongW(window, GWL_STYLE); v.ex = GetWindowLongW(window, GWL_EXSTYLE); GetWindowRect(window, &v.rect); }
        if (cover(window, target, GetAncestor(real_foreground(), GA_ROOT) == window)) { v.on = TRUE; swap->SetPrivateData(VIRTUAL_ID, sizeof(v), &v); return S_OK; }
    }
    if (v.on) {
        Virtual none{}; swap->SetPrivateData(VIRTUAL_ID, sizeof(none), &none);
        if (window) {
            SetWindowLongW(window, GWL_STYLE, (v.style & ~(WS_MINIMIZE | WS_MAXIMIZE)) | WS_VISIBLE); SetWindowLongW(window, GWL_EXSTYLE, v.ex & ~WS_EX_TOPMOST);
            SetWindowPos(window, nullptr, v.rect.left, v.rect.top, v.rect.right - v.rect.left, v.rect.bottom - v.rect.top, SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOOWNERZORDER);
        }
        if (!full) return S_OK;
    }
    return swap_set(swap, full, target);
}
// THE FIRST MENU: the way out of the real mode is taken here, in the game's own thread, while it
// still has the focus and before the dashboard comes up. Left to DXGI, it happens under the
// menu and Windows hands the focus to some other window in the middle of it.
static bool leave_exclusive(IDXGISwapChain* swap) {
    static std::atomic<ULONGLONG> again{0};
    asked_fullscreen.store(true);
    if (GetTickCount64() < again.load()) return false;
    again.store(GetTickCount64() + 1000);
    DXGI_SWAP_CHAIN_DESC desc{};
    if (FAILED(swap_desc(swap, &desc)) || !desc.OutputWindow) return false;
    IDXGIOutput* output = nullptr; swap->GetContainingOutput(&output);
    Virtual v{TRUE, GetWindowLongW(desc.OutputWindow, GWL_STYLE), GetWindowLongW(desc.OutputWindow, GWL_EXSTYLE), {}};
    if (SUCCEEDED(swap_set(swap, FALSE, nullptr))) {
        // The window as the game had it before going fullscreen, for the day it leaves it.
        v.style = GetWindowLongW(desc.OutputWindow, GWL_STYLE); v.ex = GetWindowLongW(desc.OutputWindow, GWL_EXSTYLE); GetWindowRect(desc.OutputWindow, &v.rect);
        cover(desc.OutputWindow, output, true);
        // The copy model goes on as it is and the game never knows. The flip model needs new
        // buffers, and while the game holds the old ones only it can make them: it is told the
        // truth, does what it does after any Alt+Tab, and asks for fullscreen again.
        bool flip = desc.SwapEffect == DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL || desc.SwapEffect == DXGI_SWAP_EFFECT_FLIP_DISCARD;
        if (!flip || SUCCEEDED(swap->ResizeBuffers(0, 0, 0, DXGI_FORMAT_UNKNOWN, desc.Flags))) swap->SetPrivateData(VIRTUAL_ID, sizeof(v), &v);
        really_exclusive.store(false);
    }
    if (output) output->Release();
    return true;
}
static void before_present(IDXGISwapChain* swap, UINT flags) {
    if (flags & DXGI_PRESENT_TEST) return;
    static std::atomic<unsigned> count{0};
    bool asked_now = menu_flag();
    if (!asked_now && !just_arrived() && count++ % 16) return;
    BOOL real = FALSE;
    if (FAILED(swap_get(swap, &real, nullptr))) return;
    really_exclusive.store(real != FALSE);
    if (real) asked_fullscreen.store(true);
    // THE MONITOR GOES DARK ON THE WAY OUT (a second or more with HDR), so it is not left for the
    // menu: it happens once, soon after the game's own switch into fullscreen. A game that finds
    // another way back in is left alone after the second time, or the screen would never stop.
    static std::atomic<int> early{0};
    if (!real || !virtual_wanted() || (InterlockedCompareExchange(&state->menu, 0, 0) & 4)) return;
    if (asked_now) leave_exclusive(swap);
    else if (((asked() & 4) || just_arrived()) && early.load() < 2 && leave_exclusive(swap)) ++early;
}
/* THE OVERLAY THAT CAME BACK FOR MORE (only while `find_running` shows it). Steam's (inside the game even when it is turned off) looks at
 * the table again on every swap chain. Finding our function there, it hooks that too, and keeps one
 * single "original" for both: DXGI's `Present` leads to it, it leads to us, we lead to DXGI's, and
 * round again until the stack ends. Games opened by the dashboard died seconds in (Hollow Knight,
 * Resident Evil 2). The second time round within one frame leaves by the bare entry. */
static SwapPresentFn bare_present; static SwapPresent1Fn bare_present1;
template<typename T, typename Call> static HRESULT one_lap(IDXGISwapChain* swap, UINT flags, T mine, T next, T bare, Call call) {
    static thread_local IDXGISwapChain* inside = nullptr;
    static std::atomic<bool> loops{false};
    if (inside == swap) { loops.store(true); return call(bare); }
    auto outer = inside; inside = swap;
    before_present(swap, flags);
    // The one that hooked both has already run for this frame: once is enough.
    bool ran = loops.load() && follow(reinterpret_cast<const void*>(mine)) == follow(reinterpret_cast<const void*>(next));
    auto result = call(ran ? bare : next);
    inside = outer;
    return result;
}
// What the class has now: an overlay may have put its own there since.
template<typename T> static T class_method(int slot, T mine, T system) {
    auto now = reinterpret_cast<T>(class_table[slot]);
    return now == mine ? system : now;
}
static HRESULT STDMETHODCALLTYPE quiet_present(IDXGISwapChain* swap, UINT interval, UINT flags) {
    adopt(swap, nullptr);
    return one_lap<SwapPresentFn>(swap, flags, quiet_present, class_method<SwapPresentFn>(PRESENT, quiet_present, swap_present), bare_present, [&](SwapPresentFn f) { return f(swap, interval, flags); });
}
static HRESULT STDMETHODCALLTYPE quiet_present1(IDXGISwapChain1* swap, UINT interval, UINT flags, const DXGI_PRESENT_PARAMETERS* parameters) {
    adopt(swap, nullptr);
    return one_lap<SwapPresent1Fn>(swap, flags, quiet_present1, class_method<SwapPresent1Fn>(PRESENT1, quiet_present1, swap_present1), bare_present1, [&](SwapPresent1Fn f) { return f(swap, interval, flags, parameters); });
}
static HRESULT STDMETHODCALLTYPE quiet_swap_get(IDXGISwapChain* swap, BOOL* full, IDXGIOutput** target) {
    adopt(swap, _ReturnAddress());
    auto result = swap_get(swap, full, target);
    if (FAILED(result) || !virtual_of(swap).on) return result;
    if (full) *full = TRUE;
    if (target && !*target) swap->GetContainingOutput(target);
    return result;
}
static HRESULT STDMETHODCALLTYPE quiet_swap_desc(IDXGISwapChain* swap, DXGI_SWAP_CHAIN_DESC* desc) {
    adopt(swap, _ReturnAddress());
    auto result = swap_desc(swap, desc);
    if (SUCCEEDED(result) && desc && virtual_of(swap).on) desc->Windowed = FALSE;
    return result;
}
static HRESULT STDMETHODCALLTYPE quiet_swap_full_desc(IDXGISwapChain1* swap, DXGI_SWAP_CHAIN_FULLSCREEN_DESC* desc) {
    auto result = swap_full_desc(swap, desc);
    if (SUCCEEDED(result) && desc && virtual_of(swap).on) desc->Windowed = FALSE;
    return result;
}
// In fullscreen this changes the monitor's mode; here the picture is stretched to the window.
static HRESULT STDMETHODCALLTYPE quiet_swap_target(IDXGISwapChain* swap, const DXGI_MODE_DESC* mode) {
    return virtual_of(swap).on ? S_OK : swap_target(swap, mode);
}
// EVERY OVERLAY WANTS `Present`. Some write their jump over its first bytes again whenever a swap
// chain is created, and a jump of ours there is simply gone (seen on this PC). A table is nobody's:
// whatever they do to the code still runs, after ours.
static bool change_slot(void** slot, void* from, void* to) {
    DWORD before = 0;
    if (!VirtualProtect(slot, sizeof(void*), PAGE_READWRITE, &before)) return false;
    bool done = InterlockedCompareExchangePointer(slot, to, from) == from;
    DWORD ignored = 0; VirtualProtect(slot, sizeof(void*), before, &ignored);
    return done;
}
static void show_in_class(bool on) {
    auto mine = reinterpret_cast<void*>(&quiet_present), mine1 = reinterpret_cast<void*>(&quiet_present1);
    auto system = reinterpret_cast<void*>(swap_present), system1 = reinterpret_cast<void*>(swap_present1);
    if (system) change_slot(&class_table[PRESENT], on ? system : mine, on ? mine : system);
    if (system1) change_slot(&class_table[PRESENT1], on ? system1 : mine1, on ? mine1 : system1);
}
/* A SWAP CHAIN OLDER THAN US says nothing but `Present`: ours goes into the class's table for the one frame
 * that brings it. Only when the game is well past its start, or somebody is waiting for the menu. */
static void find_running(ULONGLONG process_age, bool waiting) {
    static ULONGLONG next = 0, last = 0; static unsigned tries = 0;
    if (!class_table) return;
    // An overlay that writes in the class's table after us is still heard.
    for (int i = 0; i < TABLE_METHODS; ++i) if (i != PRESENT && i != PRESENT1) own_table[i] = class_table[i];
    if (adopted.load()) return;
    auto now = GetTickCount64();
    if (!next) next = now + (process_age > 8000 ? 0 : 3000);
    if (now < next && !(waiting && now - last >= 1000)) return;
    show_in_class(true);
    for (int i = 0; i < 20 && !adopted.load(); ++i) Sleep(2);
    show_in_class(false);
    last = GetTickCount64();
    next = last + (++tries < 10 ? 5000 : 30000);
}
// The methods are found in the class's table, at the place the helper read (see `swap_table.h`); the
// class is the one of every swap chain games make (checked, 32 and 64 bits). Only code of the system's
// DXGI is ever hooked (never another overlay's), and nothing is created inside the game.
static bool swap_done = false;
static const SwapTable* known_table = nullptr;
static void swap_hooks() {
    if (swap_done || !known_table || !known_table->ready) return;
    auto module = system_dxgi();
    if (!module) return;
    swap_done = true;
    auto image = image_of(module);
    if (image->FileHeader.TimeDateStamp != known_table->stamp || image->OptionalHeader.SizeOfImage != known_table->size || !pin(module)) return;
    auto table = reinterpret_cast<void**>(reinterpret_cast<BYTE*>(module) + known_table->place);
    auto ours = [&](void* address) { return address && module_of(address) == module; };
    if (ours(table[10]) && ours(table[11]) && ours(table[12]) && ours(table[14])
        && quiet_hook<SwapDescFn>(table[12], quiet_swap_desc, &swap_desc) && quiet_hook<SwapGetFn>(table[11], quiet_swap_get, &swap_get)
        && quiet_hook<SwapTargetFn>(table[14], quiet_swap_target, &swap_target)) {
        if (ours(table[19])) quiet_hook<SwapFullDescFn>(table[19], quiet_swap_full_desc, &swap_full_desc);
        quiet_hook<SwapSetFn>(table[10], quiet_swap_set, &swap_set);
        // Last: they need the others.
        // And never without the way out (see `one_lap`).
        MEMORY_BASIC_INFORMATION area{};
        auto first = table - TABLE_BEFORE;
        if (swap_set && VirtualQuery(table, &area, sizeof(area)) && static_cast<void*>(first) >= area.BaseAddress) {
            // The class has private methods past the public ones, and what names it is just before.
            auto until = reinterpret_cast<void**>(static_cast<BYTE*>(area.BaseAddress) + area.RegionSize);
            for (int i = 0; i < TABLE_BEFORE + TABLE_SPAN && first + i < until; ++i) own_store[i] = first[i];
            auto place = [&](int slot, auto replacement, auto* original, auto* bare) {
                using T = decltype(replacement);
                if (!ours(table[slot]) || (*bare = reinterpret_cast<T>(bare_entry(table[slot]))) == nullptr) return false;
                *original = reinterpret_cast<T>(table[slot]);
                own_table[slot] = reinterpret_cast<void*>(replacement);
                return true;
            };
            bool one = place(PRESENT, &quiet_present, &swap_present, &bare_present);
            bool two = place(PRESENT1, &quiet_present1, &swap_present1, &bare_present1);
            if (one || two) {
                MemoryBarrier();
                class_table = table;
                if (ours(table[9])) quiet_hook<SwapBufferFn>(table[9], quiet_swap_buffer, &swap_buffer);
            }
        }
    }
}
