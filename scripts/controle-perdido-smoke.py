"""O controle não pode se perder: um controle virtual do Windows aperta, a leitura principal fica muda com
ele ligado, volta, e o aparelho sai e entra de novo. Uso: python controle-perdido-smoke.py <programa de testes>

O Matrix aberto também vê o controle virtual: só o direcional é apertado."""
import pathlib, queue, subprocess, sys, threading, time
SEM = 0x08000000
AQUI = pathlib.Path(__file__).parent


def abrir(cmd):
    p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
                         encoding="utf-8", errors="replace", bufsize=1, creationflags=SEM)
    q = queue.Queue()
    threading.Thread(target=lambda: [q.put(l.strip()) for l in p.stdout], daemon=True).start()
    return p, q


def espera(q, texto, prazo=20):
    fim = time.time() + prazo
    while time.time() < fim:
        try:
            l = q.get(timeout=0.2)
        except queue.Empty:
            continue
        if texto in l:
            return l
    raise SystemExit(f"não veio: {texto}")


def manda(p, l):
    p.stdin.write(l + "\n")
    p.stdin.flush()


def controle():
    p, q = abrir(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(AQUI / "controle_virtual.ps1")])
    espera(q, "pronto")
    return p


def apertos(pad, q, n=4):
    while not q.empty():
        q.get()
    for i in range(n):
        manda(pad, "botao " + ("DPadRight" if i % 2 == 0 else "DPadLeft"))
        time.sleep(0.12)
        manda(pad, "solta")
        time.sleep(0.68)
    linhas = []
    while not q.empty():
        l = q.get()
        if l.startswith("chegou"):
            linhas.append(l.rsplit(" ", 1)[1])
    return linhas


prova, q = abrir([sys.argv[1], "controle_perdido_ao_vivo", "--ignored", "--nocapture", "--test-threads=1"])
espera(q, "pronto")
pad = controle()
time.sleep(2)
certo = True


def passo(nome, minimo):
    global certo
    v = apertos(pad, q)
    ok = minimo <= len(v) <= 4
    certo &= ok
    print(f"{'ok  ' if ok else 'ERRO'} {nome}: chegaram {len(v)} de 4 {v}", flush=True)


try:
    passo("ligado", 4)
    manda(prova, "calar")
    print(espera(q, "calado"))
    passo("leitura principal muda", 3)
    passo("ainda muda", 4)
    manda(prova, "falar")
    espera(q, "falando")
    passo("leitura principal de volta", 4)
    for i in (1, 2):
        manda(pad, "fim")
        pad.wait(10)
        time.sleep(1)
        pad = controle()
        time.sleep(2)
        passo(f"saiu e voltou, {i}", 4)
finally:
    for p in (pad, prova):
        try:
            manda(p, "fim")
            p.wait(5)
        except Exception:
            p.kill()
print("CERTO" if certo else "COM ERRO")
sys.exit(0 if certo else 1)
