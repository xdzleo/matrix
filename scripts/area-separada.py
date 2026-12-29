"""Roda um programa numa area de trabalho separada, que ninguem ve: as janelas dele e dos filhos
nao aparecem na tela nem na barra de quem esta usando a maquina.

NADA PODE FICAR PARA TRAS. Um programa da pessoa que nasce aqui (a Steam, em 27/12/2026) segue
invisivel depois do teste, e os jogos dele tambem. O Matrix, com MATRIX_AREA_SEPARADA, nao mexe em
launcher nenhum; se mesmo assim sobrar alguem, este script diz quem e sai com 97, sem matar ninguem.

    python -I scripts/area-separada.py saida.txt programa.exe argumentos...
"""
import ctypes, subprocess, sys, os
from ctypes import wintypes as w

u, k = ctypes.WinDLL('user32', use_last_error=True), ctypes.WinDLL('kernel32', use_last_error=True)


class SI(ctypes.Structure):
    _fields_ = [('cb', w.DWORD), ('r', w.LPWSTR), ('desk', w.LPWSTR), ('title', w.LPWSTR)] + [(f'n{i}', w.DWORD) for i in range(8)] + [
        ('show', w.WORD), ('cr2', w.WORD), ('r2', ctypes.c_void_p), ('i', w.HANDLE), ('o', w.HANDLE), ('e', w.HANDLE)]


class PI(ctypes.Structure):
    _fields_ = [('p', w.HANDLE), ('t', w.HANDLE), ('pid', w.DWORD), ('tid', w.DWORD)]


nome = f'matrix-separada-{os.getpid()}'
u.CreateDesktopW.restype = w.HANDLE
u.CreateDesktopW.argtypes = [w.LPCWSTR, w.LPCWSTR, ctypes.c_void_p, w.DWORD, w.DWORD, ctypes.c_void_p]
area = u.CreateDesktopW(nome, None, None, 0, 0x10000000, None)
if not area:
    raise ctypes.WinError(ctypes.get_last_error())
os.environ['MATRIX_AREA_SEPARADA'] = '1'
with open(sys.argv[1], 'wb') as f:
    import msvcrt
    h = msvcrt.get_osfhandle(f.fileno())
    os.set_handle_inheritable(h, True)
    si, pi = SI(), PI()
    si.cb, si.desk, si.n7, si.o, si.e = ctypes.sizeof(SI), 'WinSta0\\' + nome, 0x100, h, h
    linha = ctypes.create_unicode_buffer(subprocess.list2cmdline(sys.argv[2:]))
    if not k.CreateProcessW(None, linha, None, None, True, 0x08000000, None, None, ctypes.byref(si), ctypes.byref(pi)):
        raise ctypes.WinError(ctypes.get_last_error())
    if k.WaitForSingleObject(w.HANDLE(pi.p), int(__import__('os').environ.get('AREA_PRAZO', '180')) * 1000):
        k.TerminateProcess(w.HANDLE(pi.p), 9)
    codigo = w.DWORD()
    k.GetExitCodeProcess(w.HANDLE(pi.p), ctypes.byref(codigo))

CB = ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
k.OpenProcess.restype = w.HANDLE


def sobraram():
    pids = {}

    @CB
    def ver(h, _):
        p = w.DWORD()
        u.GetWindowThreadProcessId(w.HWND(h), ctypes.byref(p))
        a = k.OpenProcess(0x1000, False, p.value)
        if a:
            b, n = ctypes.create_unicode_buffer(1024), w.DWORD(1024)
            k.QueryFullProcessImageNameW(w.HANDLE(a), 0, b, ctypes.byref(n))
            k.CloseHandle(w.HANDLE(a))
            pids[p.value] = b.value
        return True
    u.EnumDesktopWindows(w.HANDLE(area), ver, 0)
    return {p: e for p, e in pids.items() if not e.lower().startswith(os.environ['SystemRoot'].lower())}


import time
for _ in range(20):
    resto = sobraram()
    if not resto:
        break
    time.sleep(.25)
else:
    print(f'FICOU PROGRAMA NA AREA INVISIVEL {nome}: {resto}. Feche-o e abra de novo na area normal.', file=sys.stderr)
    sys.exit(97)
sys.exit(codigo.value)
