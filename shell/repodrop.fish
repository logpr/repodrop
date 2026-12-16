status is-interactive; or return

function _repodrop_accept_line
    set -l candidate (commandline --current-buffer)
    if string match --quiet --regex '^[A-Za-z0-9]([A-Za-z0-9-]{0,37}[A-Za-z0-9])?/[A-Za-z0-9_.-]{1,100}$' -- "$candidate"
        set -l name (string split / -- "$candidate")[2]
        if not contains -- (string lower -- "$name") . .. .git
            if not test -e "$candidate"; and not test -L "$candidate"; and command -q repodrop
                commandline --replace -- "command repodrop fetch $candidate"
            end
        end
    end
    commandline --function execute
end

for mode in default insert
    bind --mode $mode \r _repodrop_accept_line
    bind --mode $mode \n _repodrop_accept_line
end
