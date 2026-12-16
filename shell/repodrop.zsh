# RepoDrop Zsh integration. Source only in an interactive ZLE shell.
[[ -o interactive ]] || return 0

_repodrop_accept_line() {
    emulate -L zsh
    local candidate=$BUFFER
    local pattern='^[a-zA-Z0-9]([a-zA-Z0-9-]*[a-zA-Z0-9])?/[a-zA-Z0-9_.-]+$'
    local owner name
    if [[ $candidate =~ $pattern ]]; then
        owner=${candidate%%/*}
        name=${candidate#*/}
        if [[ ${#owner} -le 39 && ${#name} -le 100 &&
              $name != '.' && $name != '..' && ${(L)name} != '.git' &&
              ! -e $candidate && ! -L $candidate ]] &&
              command -v repodrop >/dev/null 2>&1; then
            BUFFER="command repodrop fetch ${(q)candidate}"
            CURSOR=${#BUFFER}
        fi
    fi
    zle .accept-line
}

zle -N _repodrop_accept_line
bindkey -M emacs '^M' _repodrop_accept_line
bindkey -M emacs '^J' _repodrop_accept_line
bindkey -M viins '^M' _repodrop_accept_line
bindkey -M viins '^J' _repodrop_accept_line
