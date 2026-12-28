#!/bin/bash
# Atraso do aviso de conquista por formato, com escritores de mentira e pastas descartáveis.
# uso: medir-conquistas.sh <executável de teste do vitrine> <pasta de trabalho> [repetições] [formatos...]
exe=$(cygpath -w "$1"); trab=$2; reps=${3:-30}; shift; shift; shift
[ $# -gt 0 ] || set -- goldberg goldberg-renomeia goldberg-partes pasta-nova codex codex-aberto skidrow razor gta6 rpcs3 xenia switch log
um() {
  d=$trab/m-$1-$$; rm -rf "$d"; mkdir -p "$d"/{roaming,local,dados,publico/Documents,pessoa/Documents}; w=$(cygpath -w "$d")
  MATRIX_MEDIDA="$w" APPDATA="$w\\roaming" LOCALAPPDATA="$w\\local" PROGRAMDATA="$w\\dados" PUBLIC="$w\\publico" USERPROFILE="$w\\pessoa" MEDIR=$1 REPS=$reps \
    "$exe" conquistas_medida::atraso_do_aviso --exact --ignored --nocapture 2>&1 | grep -E "MEDIDA|FECHAR|errado|panicked|assert" ; rm -rf "$d"
}
for f in "$@"; do um "$f" & done; wait
