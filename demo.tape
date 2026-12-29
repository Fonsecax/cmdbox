# Regenerates assets/demo.gif with https://github.com/charmbracelet/vhs
#   vhs demo.tape
# It must run against a throwaway database, so it never touches your own snippets.
# (assets/demo.gif in the repo was recorded from a real session and rendered
#  with https://github.com/asciinema/agg using the same command sequence.)

Output assets/demo.gif

Set Shell bash
Set FontSize 17
Set Width 1000
Set Height 620
Set Padding 20
Set Theme "Dracula"
Set Env CMDBOX_DB "/tmp/cmdbox-demo/cmdbox.db"
Set Env CMDBOX_CONFIG "/tmp/cmdbox-demo/config.toml"

Hide
Type "rm -rf /tmp/cmdbox-demo && mkdir -p /tmp/cmdbox-demo && cd /tmp/cmdbox-demo"
Enter
Sleep 300ms
Type "clear"
Enter
Show

Type "cmdbox add 'Pull image from GHCR' 'docker pull ghcr.io/org/app:latest' -t docker -t ghcr"
Enter
Sleep 700ms
Type "cmdbox add 'List remote branches' 'git branch -r' -t git"
Enter
Sleep 700ms
Type "cmdbox add 'Run the test suite' 'cargo test --workspace' -t rust"
Enter
Sleep 900ms

Type "clear"
Enter
Sleep 400ms

Type "cmdbox find ghcr"
Enter
Sleep 1800ms

Type "cmdbox find ghcr --json | jq -r '.[0].cmd'"
Enter
Sleep 2200ms

Type "cmdbox"
Enter
Sleep 1200ms
Type "ghcr"
Sleep 1600ms
Escape
Sleep 300ms
Type "test"
Sleep 1400ms
Ctrl+X
Sleep 1600ms
Type "n"
Sleep 700ms
Ctrl+C
Sleep 900ms
Type "exit"
Enter
