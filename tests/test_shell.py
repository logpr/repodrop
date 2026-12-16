"""Exercise installed hooks in real shells. Requires pexpect and a built binary."""
import argparse
import os
import re
from pathlib import Path
import shutil
import subprocess
import tempfile

import pexpect

ROOT = Path(__file__).resolve().parents[1]
BINARY = Path(os.environ.get("REPODROP_BINARY", ROOT / "target/debug/repodrop"))
SHELLS = {"bash": ["--noprofile", "-i"], "zsh": ["-i"], "fish": ["-i"],
          "nu": ["--no-history"], "pwsh": ["-NoLogo", "-NoExit"]}


class Terminal(pexpect.spawn):
    def read_nonblocking(self, size=1, timeout=-1):
        data = super().read_nonblocking(size, timeout)
        if "\x1b[6n" in data:
            self.send("\x1b[1;1R" * data.count("\x1b[6n"))
            data = data.replace("\x1b[6n", "")
        data = re.sub(r"\x1b\](?:[^\x07\x1b]|\x1b(?!\\))*(?:\x07|\x1b\\)", "", data)
        return re.sub(r"\x1b\[(?!6n)[0-?]*[ -/]*[@-~]", "", data)


def expect(child, text):
    # Reedline and PSReadLine ask the terminal for its cursor position.
    while True:
        pattern = pexpect.EOF if text is pexpect.EOF else re.escape(text)
        if isinstance(text, str) and text.startswith("\r\n"):
            pattern = r"[\r\n]+" + re.escape(text[2:])
        match = child.expect([pattern, re.escape("\x1b[6n")], timeout=20)
        if match == 0:
            return
        child.send("\x1b[1;1R")


def send(child, line):
    # Real terminals answer cursor queries before the next keystroke arrives.
    # Drain the line editor's final repaint after a prompt match.
    while True:
        try:
            child.read_nonblocking(65536, timeout=0.1)
        except pexpect.TIMEOUT:
            break
    child.send(line + "\r")


def ready(child, shell):
    if shell in ("bash", "zsh"):
        send(child, "PS1='DROP> '; printf '\\nREADY\\n'")
    elif shell == "fish":
        send(child, "function fish_prompt; printf 'DROP> '; end; printf '\\nREADY\\n'")
    elif shell == "nu":
        send(child, "$env.PROMPT_COMMAND = {|| 'DROP> '}; $env.PROMPT_INDICATOR = ''; print READY")
    else:
        expect(child, "> ")
        send(child, "function prompt { 'DROP> ' }; Write-Output READY")
    expect(child, "\r\nREADY\r\n")
    expect(child, "DROP> ")


def exercise(child, shell):
    send(child, "octocat/Hello-World")
    expect(child, "FETCH:fetch:octocat/Hello-World")
    expect(child, "DROP> ")
    send(child, "local/run")
    expect(child, "\r\nLOCAL_OK\r\n")
    expect(child, "DROP> ")
    send(child, "echo normal-command")
    expect(child, "\r\nnormal-command\r\n")
    expect(child, "DROP> ")
    send(child, "echo 'octocat/Hello-World'")
    expect(child, "\r\noctocat/Hello-World\r\n")
    expect(child, "DROP> ")
    send(child, "try { octocat/Hello-World }; print SHELL_OK" if shell == "nu" else "octocat/Hello-World; echo SHELL_OK")
    expect(child, "\r\nSHELL_OK\r\n")
    assert "FETCH:fetch:" not in child.before
    expect(child, "DROP> ")
    # A broken symlink is still a local path and must never become a download.
    send(child, "try { local/broken }; print SYMLINK_OK" if shell == "nu" else "local/broken; echo SYMLINK_OK")
    expect(child, "\r\nSYMLINK_OK\r\n")
    assert "FETCH:fetch:" not in child.before
    expect(child, "DROP> ")


def run(required, only):
    available = {name: shutil.which(name) for name in SHELLS}
    for name in required:
        assert available.get(name), f"Required shell missing: {name}"
    with tempfile.TemporaryDirectory(prefix="repodrop shells '") as folder:
        root = Path(folder)
        env = os.environ.copy()
        for key in ("ZDOTDIR", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME",
                    "REPODROP_POWERSHELL_PROFILE", "REPODROP_INSTALL_SHELL", "BASH_ENV", "ENV"):
            env.pop(key, None)
        env.update(HOME=folder, XDG_CONFIG_HOME=str(root / ".config"),
                   XDG_DATA_HOME=str(root / ".local/share"), XDG_CACHE_HOME=str(root / ".cache"),
                   TERM="xterm-256color", HISTFILE="/dev/null", SHELL="/bin/bash",
                   NO_COLOR="1", POWERSHELL_TELEMETRY_OPTOUT="1")
        if os.environ.get("REPODROP_TEST_ZSH_MODULES"):
            modules = os.environ["REPODROP_TEST_ZSH_MODULES"].replace("'", "'\\''")
            (root / ".zshenv").write_text(f"module_path=('{modules}' $module_path)\n")
        (root / ".bashrc").write_text("# keep this setting\n")
        (root / ".profile").write_text("export KEEP_PROFILE=yes\n")
        subprocess.run([str(BINARY), "install"], env=env, check=True, capture_output=True)
        first = (root / ".bashrc").read_text()
        subprocess.run([str(BINARY), "install"], env=env, check=True, capture_output=True)
        assert first == (root / ".bashrc").read_text()
        assert not (root / ".bash_profile").exists()
        installed = root / ".local/bin/repodrop"
        installed.write_text('#!/bin/sh\nprintf "FETCH:%s:%s\\n" "$1" "$2"\n')
        installed.chmod(0o755)
        (root / "local").mkdir()
        (root / "local/run").write_text("#!/bin/sh\nprintf 'LOCAL_OK\\n'\n")
        (root / "local/run").chmod(0o755)
        (root / "local/broken").symlink_to("does-not-exist")
        for shell, executable in available.items():
            if only and shell not in only:
                continue
            if not executable:
                print(f"SKIP: {shell} unavailable")
                continue
            child = Terminal(executable, SHELLS[shell], cwd=folder, env=env,
                                  encoding="utf-8", dimensions=(40, 160), timeout=20)
            try:
                ready(child, shell)
                exercise(child, shell)
                send(child, "exit")
                expect(child, pexpect.EOF)
                print(f"PASS: {shell} automatic startup, shortcut, local path, normal commands")
            except Exception:
                print(f"FAILED: {shell}\n{child.before!r}")
                raise
            finally:
                child.close(force=True)
        if available["zsh"] and not only:
            child = Terminal(available["bash"], SHELLS["bash"], cwd=folder, env=env,
                                  encoding="utf-8", dimensions=(40, 160))
            try:
                ready(child, "bash")
                send(child, "zsh")
                ready(child, "zsh")
                send(child, "octocat/Hello-World")
                expect(child, "FETCH:fetch:octocat/Hello-World")
                expect(child, "DROP> ")
                send(child, "bash")
                ready(child, "bash")
                send(child, "octocat/Hello-World")
                expect(child, "FETCH:fetch:octocat/Hello-World")
                print("PASS: bash -> zsh -> bash without setup commands")
            finally:
                child.close(force=True)
        subprocess.run([str(BINARY), "uninstall"], env=env, check=True, capture_output=True)
        assert (root / ".bashrc").read_text() == "# keep this setting\n"
        assert (root / ".profile").read_text() == "export KEEP_PROFILE=yes\n"
        assert not installed.exists()
        print("PASS: repeated installation and removal preserve user settings")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--require", nargs="*", default=[])
    parser.add_argument("--only", nargs="*")
    args = parser.parse_args()
    run(args.require, args.only)
