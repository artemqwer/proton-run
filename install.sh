#!/usr/bin/env bash
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: ./install.sh [--dry-run] [--yes] [--help]

Install Proton Run and the bundled omarchy-plugin/ on Omarchy.
  --dry-run  Print the plan only; do not validate, build, install, or write files.
  --yes      Accept this installer's confirmation (sudo may still prompt).
  --help     Show this help.

Run as your normal desktop user, never with sudo. Requires omarchy and pacman.
GPU-specific Vulkan drivers (including any needed 32-bit support) must already
be configured. This installer does not choose or install GPU drivers.
EOF
}

fail() { printf 'Error: %s\n' "$*" >&2; exit 1; }
dry_run=false
assume_yes=false
for arg in "$@"; do
    case "$arg" in
        --help|-h) usage; exit 0 ;;
        --dry-run) dry_run=true ;;
        --yes) assume_yes=true ;;
        *) fail "Unknown option: $arg (use --help)" ;;
    esac
done
(( EUID != 0 )) || fail 'Do not run this installer as root or via sudo.'
: "${HOME:?HOME must be set}"
config_home=${XDG_CONFIG_HOME:-"$HOME/.config"}
data_home=${XDG_DATA_HOME:-"$HOME/.local/share"}
[[ "$config_home" = /* && "$data_home" = /* ]] || fail 'XDG config/data paths must be absolute.'

self_dir=""
if [[ -n "${BASH_SOURCE[0]:-}" && "${BASH_SOURCE[0]}" != "bash" && "${BASH_SOURCE[0]}" != "-" ]]; then
    self_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P 2>/dev/null || true)
fi
if [[ -z "$self_dir" || ! -f "$self_dir/Cargo.toml" ]]; then
    # Bootstrap mode: clone/update repo then run the real installer from it.
    command -v git >/dev/null 2>&1 || fail "git is required for one-command install (sudo pacman -S --needed git)"
    src_dir="$data_home/proton-run/src"
    if [[ -d "$src_dir/.git" ]]; then
        printf 'Updating source in %s\n' "$src_dir"
        git -C "$src_dir" pull --ff-only
    else
        mkdir -p -- "$(dirname -- "$src_dir")"
        rm -rf -- "$src_dir"
        printf 'Cloning proton-run to %s\n' "$src_dir"
        git clone --depth 1 https://github.com/artemqwer/proton-run.git "$src_dir"
    fi
    exec bash "$src_dir/install.sh" "$@"
fi

repo="$self_dir"
plugin_source="$repo/omarchy-plugin"
plugin_parent="$config_home/omarchy/plugins"
plugin_dest="$plugin_parent/local.proton-run"
binary="$repo/target/release/proton-run"
packages=(base-devel umu-launcher xdg-utils desktop-file-utils libnotify icoutils git)
# Respect an existing Rust toolchain (including rustup) instead of replacing it.
if ! command -v cargo >/dev/null 2>&1 || ! command -v rustc >/dev/null 2>&1; then
    packages+=(rust)
fi
have_omarchy=true
for cmd in omarchy omarchy-shell; do
    command -v "$cmd" >/dev/null 2>&1 || have_omarchy=false
done
for cmd in pacman jq; do
    command -v "$cmd" >/dev/null 2>&1 || fail "Required command not found: $cmd"
done
[[ -f "$repo/Cargo.toml" && -f "$repo/Cargo.lock" ]] || fail 'Cargo.toml and Cargo.lock must be next to install.sh.'
if [[ ! -d "$plugin_source" ]]; then
    if "$have_omarchy"; then
        if "$dry_run"; then
            printf 'Warning: %s is missing; actual installation requires it.\n' "$plugin_source" >&2
        else
            fail "Missing bundled plugin directory: $plugin_source"
        fi
    else
        printf 'Note: omarchy plugin not found; installing runner only (generic Arch mode).\n'
    fi
fi

if "$have_omarchy"; then
cat <<EOF
This installation will:
  * Validate the source plugin with Omarchy before making installation changes.
  * Download/install packages through omarchy pkg add: ${packages[*]}.
    Omarchy handles privileges and may ask for your sudo password.
  * Build the local Rust project with --locked --release in $repo/target.
  * Install the binary under $data_home/proton-run/bin/proton-run,
    register desktop entries, and change EXE/MSI MIME defaults for this user.
  * Copy the entire plugin directory to $plugin_dest.
    An existing plugin will be backed up under $config_home/omarchy/plugin-backups.
  * Update the Omarchy bar configuration to enable local.proton-run on the right.

Existing Vulkan drivers appropriate for your GPU are required; none are selected
here. First application launch may download Proton/runtime components via umu.
No downloaded scripts are executed by this installer. No files under
/usr/share/omarchy are edited. Failures stop installation; completed package,
binary, MIME, and bar changes are not automatically rolled back.
EOF
else
cat <<EOF
This installation will (generic Arch mode):
  * Install missing packages via sudo pacman -S --needed: ${packages[*]}.
  * Build the local Rust project with --locked --release in $repo/target.
  * Install the binary under $data_home/proton-run/bin/proton-run,
    register desktop entries, and change EXE/MSI MIME defaults for this user.

Existing Vulkan drivers appropriate for your GPU are required; none are selected
here. First application launch may download Proton/runtime components via umu.
No downloaded scripts are executed by this installer. Failures stop installation;
completed package, binary, and MIME changes are not automatically rolled back.
EOF
fi

run() {
    printf '  +'
    printf ' %q' "$@"
    printf '\n'
    if ! "$dry_run"; then
        "$@"
    fi
}

if ! "$dry_run" && ! "$assume_yes"; then
    printf '\nProceed with these changes? [y/N] '
    answer=''
    if [[ -t 0 ]]; then
        read -r answer || fail 'Confirmation unavailable; use --yes to explicitly consent.'
    elif [[ -r /dev/tty ]]; then
        read -r answer < /dev/tty || fail 'Confirmation unavailable; use --yes to explicitly consent.'
    else
        fail 'Confirmation unavailable; use --yes to explicitly consent.'
    fi
    case "$answer" in
        y|Y|yes|YES) ;;
        *) printf 'Cancelled; no changes made.\n'; exit 0 ;;
    esac
fi

if "$have_omarchy"; then
    run omarchy plugin validate "$plugin_source"
    run omarchy pkg add "${packages[@]}"
else
    missing=()
    for pkg in "${packages[@]}"; do
        pacman -Qq "$pkg" >/dev/null 2>&1 || missing+=("$pkg")
    done
    if (( ${#missing[@]} > 0 )); then
        run sudo pacman -S --needed --noconfirm "${missing[@]}"
    fi
fi
# Fix both working directory and output directory regardless of the caller's cwd
# or CARGO_TARGET_DIR. The desktop installer copies this release executable.
cd -- "$repo"
run cargo build --locked --release --target-dir "$repo/target"
run "$binary" install-desktop
if "$have_omarchy"; then
    run mkdir -p -- "$plugin_parent"
    if [[ -e "$plugin_dest" || -L "$plugin_dest" ]]; then
        backup_parent="$config_home/omarchy/plugin-backups"
        backup="$backup_parent/local.proton-run.backup-$(date -u +%Y%m%dT%H%M%S)-$$"
        [[ ! -e "$backup" && ! -L "$backup" ]] || fail "Backup already exists: $backup"
        # Keep backups outside plugin discovery to avoid duplicate manifest IDs.
        run mkdir -p -- "$backup_parent"
        run mv -- "$plugin_dest" "$backup"
    fi
    plugin_tmp="$plugin_parent/.local.proton-run.tmp-$$"
    [[ ! -e "$plugin_tmp" && ! -L "$plugin_tmp" ]] || fail "Temporary plugin path already exists: $plugin_tmp"
    if ! run cp -a -- "$plugin_source" "$plugin_tmp"; then
        rm -rf -- "$plugin_tmp"
        if [[ -n "${backup:-}" ]]; then
            mv -- "$backup" "$plugin_dest"
        fi
        fail "Plugin copy failed; the previous plugin was restored"
    fi
    if ! run mv -- "$plugin_tmp" "$plugin_dest"; then
        rm -rf -- "$plugin_tmp"
        if [[ -n "${backup:-}" ]]; then
            mv -- "$backup" "$plugin_dest"
        fi
        fail "Plugin installation failed; the previous plugin was restored"
    fi
    run omarchy-shell shell rescanPlugins
    # Discovery is asynchronous; use the same sequence as omarchy plugin add.
    if ! "$dry_run"; then
        discovered=false
        for ((attempt = 0; attempt < 40; attempt++)); do
            if omarchy plugin list --json | jq -e 'any(.[]; .id == "local.proton-run")' >/dev/null; then
                discovered=true
                break
            fi
            sleep 0.05
        done
        "$discovered" || fail 'Plugin discovery timed out. Retry: omarchy-shell shell rescanPlugins; omarchy plugin enable local.proton-run --section right'
    fi
    run omarchy plugin enable local.proton-run --section right
fi

if "$dry_run"; then
    printf '\nDry run complete; no commands above were executed and no files were changed.\n'
else
    printf '\nInstallation complete. Optional diagnostic command:\n  %q doctor\n' "$data_home/proton-run/bin/proton-run"
    printf 'Run sync-shortcuts only after a Windows prefix exists (normally after first launch).\n'
fi
