if (-not [Environment]::UserInteractive -or [Console]::IsInputRedirected) { return }
Import-Module PSReadLine -ErrorAction SilentlyContinue
if (-not (Get-Command Set-PSReadLineKeyHandler -ErrorAction SilentlyContinue)) { return }

$repodropAcceptLine = {
    param($key, $arg)
    $line = $null
    $cursor = 0
    [Microsoft.PowerShell.PSConsoleReadLine]::GetBufferState([ref]$line, [ref]$cursor)
    if ($line -cmatch '^[A-Za-z0-9]([A-Za-z0-9-]{0,37}[A-Za-z0-9])?/[A-Za-z0-9_.-]{1,100}$') {
        $name = $line.Split('/')[1]
        if ($name -notin @('.', '..', '.git') -and
            -not (Get-Item -LiteralPath $line -Force -ErrorAction SilentlyContinue) -and
            (Get-Command repodrop -CommandType Application -ErrorAction SilentlyContinue)) {
            [Microsoft.PowerShell.PSConsoleReadLine]::Replace(0, $line.Length, "repodrop fetch $line")
        }
    }
    [Microsoft.PowerShell.PSConsoleReadLine]::AcceptLine($key, $arg)
}
Set-PSReadLineKeyHandler -Chord Enter,Ctrl+j -ScriptBlock $repodropAcceptLine
if ((Get-PSReadLineOption).EditMode -eq 'Vi') {
    Set-PSReadLineKeyHandler -Chord Enter,Ctrl+j -ViMode Insert -ScriptBlock $repodropAcceptLine
}
Remove-Variable repodropAcceptLine
