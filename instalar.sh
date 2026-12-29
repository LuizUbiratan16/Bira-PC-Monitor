#!/usr/bin/env bash
# Instala o Bira PC Monitor no Linux, só para o seu usuário, sem root.
# No pacote pronto ele usa o executável que veio junto; no código-fonte, compila antes.
#
#   ./instalar.sh                 compila (se preciso) e instala
#   ./instalar.sh --so-compilar   só gera o executável em target/release
#   ./instalar.sh --remover       desinstala
set -euo pipefail

aqui="$(cd "$(dirname "$(readlink -f "$0")")" && pwd)"
bin="$HOME/.local/bin/bira-pc-monitor"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
atalho="$apps/bira-pc-monitor.desktop"

erro() {
    printf '%s\n' "$@" >&2
    exit 1
}

compilar() {
    [ -f "$aqui/Cargo.toml" ] || erro "Não há código-fonte nem executável nesta pasta."
    if ! command -v cargo >/dev/null || ! command -v cc >/dev/null; then
        erro "Para compilar faltam o Rust (1.95 ou mais novo) e um compilador C." \
            "  Arch:          sudo pacman -S --needed rust base-devel" \
            "  Debian/Ubuntu: sudo apt install build-essential curl" \
            "  Fedora:        sudo dnf install gcc curl" \
            "No Debian, no Ubuntu e no Fedora, instale o Rust por https://rustup.rs" \
            "(o do repositório costuma ser antigo). Depois rode este script de novo."
    fi
    versao="$(rustc --version | cut -d' ' -f2)"
    if [ "$(printf '1.95.0\n%s\n' "${versao%%-*}" | sort -V | head -n1)" != "1.95.0" ]; then
        erro "O Rust $versao é antigo; é preciso o 1.95 ou mais novo (rustup update)."
    fi
    echo "Compilando. Na primeira vez baixa as dependências e leva alguns minutos..."
    cargo build --release --locked -p bira-pc-monitor --manifest-path "$aqui/Cargo.toml"
}

acao="${1:-}"
case "$acao" in
    "" | --so-compilar) ;;
    --remover)
        rm -f "$bin" "$atalho"
        echo "Bira PC Monitor removido. As configurações continuam em ~/.config/bira-pc-monitor."
        exit
        ;;
    *) erro "Opção desconhecida: $acao" "Use: ./instalar.sh [--so-compilar | --remover]" ;;
esac

if [ -x "$aqui/bira-pc-monitor" ] && [ "$acao" != --so-compilar ]; then
    origem="$aqui/bira-pc-monitor"
else
    compilar
    origem="${CARGO_TARGET_DIR:-$aqui/target}/release/bira-pc-monitor"
fi

if [ "$acao" = --so-compilar ]; then
    echo "Executável pronto: $origem"
    exit
fi

desktop="$aqui/bira-pc-monitor.desktop"
[ -f "$desktop" ] || desktop="$aqui/packaging/bira-pc-monitor.desktop"
install -Dm755 "$origem" "$bin"
mkdir -p "$apps"
# Caminho completo: nem todo ambiente gráfico tem ~/.local/bin no PATH.
sed "s|^Exec=.*|Exec=\"$bin\"|" "$desktop" >"$atalho"
echo "Instalado em $bin."
echo "Abra pelo menu de aplicativos (Bira PC Monitor) ou rode: $bin"
