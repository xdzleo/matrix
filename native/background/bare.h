// THE FUNCTION AS THE SYSTEM WROTE IT, WHOEVER HAS PATCHED IT. Overlays write a jump over the first
// bytes. The untouched ones are still in the DLL's file: run those, then go on past any jump.
#pragma once
#include <cstring>
#ifdef _WIN64
#include "../../vendor/minhook/src/hde/hde64.h"
using Hde = hde64s;
static unsigned hde(const void* code, Hde* out) { return hde64_disasm(code, out); }
static constexpr unsigned HDE_BAD = F_ERROR, HDE_RELATIVE = F_RELATIVE;
#else
#include "../../vendor/minhook/src/hde/hde32.h"
using Hde = hde32s;
static unsigned hde(const void* code, Hde* out) { return hde32_disasm(code, out); }
static constexpr unsigned HDE_BAD = F_ERROR, HDE_RELATIVE = F_RELATIVE;
#endif
// The longest jump in use is 14 bytes (`jmp [rip]` and its address).
static constexpr unsigned BARE_COVERS = 16;

// Null when the start of the function cannot be moved: then there is no way under the overlays.
static void* bare_entry(void* function) {
    HMODULE module{}; wchar_t path[MAX_PATH]{};
    if (!GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, reinterpret_cast<LPCWSTR>(function), &module)
        || !GetModuleFileNameW(module, path, MAX_PATH)) return nullptr;
    // A second view of the image: LoadLibrary would hand back the patched one already loaded.
    auto file = CreateFileW(path, GENERIC_READ | GENERIC_EXECUTE, FILE_SHARE_READ | FILE_SHARE_DELETE, nullptr, OPEN_EXISTING, 0, nullptr);
    if (file == INVALID_HANDLE_VALUE) return nullptr;
    auto mapping = CreateFileMappingW(file, nullptr, PAGE_READONLY | SEC_IMAGE, 0, 0, nullptr);
    auto base = mapping ? static_cast<BYTE*>(MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0)) : nullptr;
    if (mapping) CloseHandle(mapping);
    CloseHandle(file);
    if (!base) return nullptr;
    auto live = static_cast<BYTE*>(function);
    auto clean = base + (live - reinterpret_cast<BYTE*>(module));
    auto made = static_cast<BYTE*>(VirtualAlloc(nullptr, 64, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE));
    unsigned done = 0; bool good = made != nullptr;
    while (good && done < BARE_COVERS) {
        Hde one{}; auto size = hde(clean + done, &one);
        good = size && !(one.flags & HDE_BAD) && one.opcode != 0xC3 && one.opcode != 0xC2 && one.opcode != 0xCC;
        if (!good) break;
        memcpy(made + done, clean + done, size);
#ifdef _WIN64
        good = !(one.flags & HDE_RELATIVE) && !((one.flags & F_MODRM) && one.modrm_mod == 0 && one.modrm_rm == 5);
#else
        // 32 bits reaches everything: a relative call only needs its distance corrected.
        if (one.flags & HDE_RELATIVE) {
            good = one.opcode == 0xE8 && size == 5;
            if (good) *reinterpret_cast<LONG*>(made + done + 1) += LONG((live + done) - (made + done));
        }
#endif
        done += size;
    }
    // Same version in memory and on disk, and nobody's jump goes further than what was copied.
    good = good && memcmp(live + done, clean + done, BARE_COVERS) == 0;
    if (good) {
        auto next = live + done; auto jump = made + done;
#ifdef _WIN64
        const BYTE far_jump[6] = {0xFF, 0x25, 0, 0, 0, 0};
        memcpy(jump, far_jump, 6); memcpy(jump + 6, &next, 8);
#else
        *jump = 0xE9; LONG distance = LONG(next - (jump + 5)); memcpy(jump + 1, &distance, 4);
#endif
        DWORD before = 0;
        good = VirtualProtect(made, 64, PAGE_EXECUTE_READ, &before) != 0;
        FlushInstructionCache(GetCurrentProcess(), made, 64);
    }
    UnmapViewOfFile(base);
    if (!good && made) { VirtualFree(made, 0, MEM_RELEASE); made = nullptr; }
    return made;
}
// Where the code really goes: through the jump an overlay left at its start, and its relays.
static const void* follow(const void* code) {
    auto at = static_cast<const BYTE*>(code);
    for (int i = 0; i < 4; ++i) {
        LONG distance = 0; const BYTE* next = nullptr;
        if (at[0] == 0xE9) { memcpy(&distance, at + 1, 4); next = at + 5 + distance; }
        else if (at[0] == 0xEB) next = at + 2 + static_cast<signed char>(at[1]);
        else if (at[0] == 0xFF && at[1] == 0x25) {
            memcpy(&distance, at + 2, 4);
#ifdef _WIN64
            memcpy(&next, at + 6 + distance, sizeof(next));
#else
            memcpy(&next, reinterpret_cast<const void*>(distance), sizeof(next));
#endif
        }
        else break;
        at = next;
    }
    return at;
}
