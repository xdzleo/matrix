#!/bin/bash
# Atraso do aviso de conquista por formato, com escritores de mentira e pastas descartáveis.
# uso: medir-conquistas.sh <executável de teste do vitrine> <pasta de trabalho> [repetições] [formatos...]
# parado (repetições 0): gasto sem conquista, um formato por vez, e as outras threads que esperam: ... 0 parado
exe=$(cygpath -w "$1"); trab=$2; reps=${3:-30}; shift; shift; shift
outra() {
  d=$trab/p-${1##*:}-$$; rm -rf "$d"; mkdir -p "$d"/{roaming,local}; w=$(cygpath -w "$d")
  MATRIX_MEDIDA="$w" APPDATA="$w\\roaming" LOCALAPPDATA="$w\\local" "$exe" $1 --exact --ignored --nocapture 2>&1 | grep -E "PARADO|MEDIDA|steam aberta|panicked"; rm -rf "$d"
}
if [ "$1" = parado ]; then
  for t in sources::medida::fichas_paradas steam_loja::medida::downloads_parados emulador_aberto::medida::emulador_parado; do outra $t & done; wait
  exit
fi
[ $# -gt 0 ] || set -- goldberg goldberg-renomeia goldberg-partes pasta-nova codex codex-aberto skidrow razor gta6 rpcs3 xenia switch log
um() {
  d=$trab/m-$1-$$; rm -rf "$d"; mkdir -p "$d"/{roaming,local,dados,publico/Documents,pessoa/Documents}; w=$(cygpath -w "$d")
  MATRIX_MEDIDA="$w" APPDATA="$w\\roaming" LOCALAPPDATA="$w\\local" PROGRAMDATA="$w\\dados" PUBLIC="$w\\publico" USERPROFILE="$w\\pessoa" MEDIR=$1 REPS=$reps \
    "$exe" conquistas_medida::atraso_do_aviso --exact --ignored --nocapture 2>&1 | grep -E "MEDIDA|FECHAR|PARADO|REGRAVANDO|errado|panicked|assert" ; rm -rf "$d"
}
for f in "$@"; do um "$f" & done; wait
