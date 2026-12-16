# RepoDrop Bash integration. Source only in an interactive Readline shell.
[[ $- == *i* ]] || return 0

_repodrop_rewrite_line() {
    local candidate=$READLINE_LINE
    local pattern='^[a-zA-Z0-9]([a-zA-Z0-9-]*[a-zA-Z0-9])?/[a-zA-Z0-9_.-]+$'
    local owner name
    [[ $candidate =~ $pattern ]] || return 0
    owner=${candidate%%/*}
    name=${candidate#*/}
    [[ ${#owner} -le 39 && ${#name} -le 100 ]] || return 0
    [[ $name != '.' && $name != '..' && ${name,,} != '.git' ]] || return 0
    [[ ! -e $candidate && ! -L $candidate ]] || return 0
    command -v repodrop >/dev/null 2>&1 || return 0
    printf -v READLINE_LINE 'command repodrop fetch %q' "$candidate"
    READLINE_POINT=${#READLINE_LINE}
}

# A private key sequence rewrites the buffer, followed by the native accept-line.
# Unlike command_not_found_handle, this also works for a word containing '/'.
# The binding deliberately affects Enter only in emacs and vi-insert keymaps.
for _repodrop_keymap in emacs-standard vi-insert; do
    bind -m "$_repodrop_keymap" -x '"\e[99~":_repodrop_rewrite_line'
    bind -m "$_repodrop_keymap" '"\e[98~":accept-line'
    bind -m "$_repodrop_keymap" '"\C-m":"\e[99~\e[98~"'
    bind -m "$_repodrop_keymap" '"\C-j":"\e[99~\e[98~"'
done
unset _repodrop_keymap
