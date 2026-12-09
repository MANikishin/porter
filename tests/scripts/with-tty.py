"""Runs a command on a new pseudo-terminal, as a user's Terminal would.

    python3 with-tty.py ANSWER PROMPT -- CMD [ARGS...]

The command's /dev/tty, stdout and stderr are the terminal (merged, as a
user sees them). When its output contains PROMPT, ANSWER and a newline are
typed; ANSWER "<eof>" types Ctrl-D instead. The output goes to our stdout
with CR LF turned into LF, and we exit with the command's exit code (128 + n
for signal n). Gives up after 60 s.

Used by tests/scripts/install-script.test.ts: `script(1)` differs between
macOS and Linux, and BSD `script` sends EOF as soon as its own standard input
ends, before the command has asked anything.
"""

import os
import pty
import signal
import sys


def main() -> int:
    answer, prompt = sys.argv[1], sys.argv[2].encode()
    if sys.argv[3] != "--":
        sys.exit("usage: with-tty.py ANSWER PROMPT -- CMD [ARGS...]")
    cmd = sys.argv[4:]
    signal.alarm(60)
    pid, fd = pty.fork()
    if pid == 0:
        os.execvp(cmd[0], cmd)
    out = b""
    answered = False
    while True:
        try:
            chunk = os.read(fd, 4096)
        except OSError:  # EIO on Linux once the command has exited
            break
        if not chunk:
            break
        out += chunk
        if not answered and prompt in out:
            answered = True
            os.write(fd, b"\x04" if answer == "<eof>" else answer.encode() + b"\n")
    _, status = os.waitpid(pid, 0)
    sys.stdout.write(out.replace(b"\r\n", b"\n").decode("utf-8", "replace"))
    if os.WIFSIGNALED(status):
        return 128 + os.WTERMSIG(status)
    return os.WEXITSTATUS(status)


if __name__ == "__main__":
    sys.exit(main())
