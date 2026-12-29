#!/usr/bin/env bash
# Gera dist/bira-pc-monitor-<versão>-linux-<arquitetura>.tar.gz com o executável já compilado.
# O executável exige uma glibc igual ou mais nova que a da máquina que compilou: o pacote para
# distribuir sai do CI, em Ubuntu 22.04.
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")/../.."

versao="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)"
nome="bira-pc-monitor-$versao-linux-$(uname -m)"
./instalar.sh --so-compilar

rm -rf "dist/$nome"
mkdir -p "dist/$nome"
cp "${CARGO_TARGET_DIR:-target}/release/bira-pc-monitor" instalar.sh \
    packaging/bira-pc-monitor.desktop packaging/linux/LEIA-ME.txt "dist/$nome/"
tar -C dist -czf "dist/$nome.tar.gz" "$nome"
rm -rf "dist/$nome"
echo "Pacote pronto: dist/$nome.tar.gz"
