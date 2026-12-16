def _repodrop-rewrite [] {
    let candidate = (commandline)
    mut replacement = $candidate
    if $candidate =~ '^[A-Za-z0-9]([A-Za-z0-9-]{0,37}[A-Za-z0-9])?/[A-Za-z0-9_.-]{1,100}$' {
        let name = ($candidate | split row '/' | last | str downcase)
        if $name not-in ['.' '..' '.git'] and not ($candidate | path exists --no-symlink) {
            $replacement = $'repodrop fetch ($candidate)'
        }
    }
    commandline edit --replace --accept $replacement
}

$env.config.keybindings = ($env.config.keybindings | where name not-in ['repodrop_enter' 'repodrop_ctrl_j'])
$env.config.keybindings ++= [
    {
        name: repodrop_enter
        modifier: none
        keycode: enter
        mode: [emacs vi_insert vi_normal]
        event: { send: executehostcommand cmd: '_repodrop-rewrite' }
    }
    {
        name: repodrop_ctrl_j
        modifier: control
        keycode: char_j
        mode: [emacs vi_insert vi_normal]
        event: { send: executehostcommand cmd: '_repodrop-rewrite' }
    }
]
