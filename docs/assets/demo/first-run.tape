# kurama-first-run.png: the home screen where nothing is configured.
# Run from the repository root after docs/assets/demo/setup.sh.
Output "/tmp/kurama-demo/first-run.gif"
Source "docs/assets/demo/settings.tape"

Hide
Type "source /tmp/kurama-demo/env.sh; export HOME=/tmp/kurama-demo/new; cd; kurama --version; clear"
Enter
Sleep 5s
Show

Type "kurama"
Enter
Sleep 2s
Screenshot "docs/assets/kurama-first-run.png"
Sleep 500ms
Type "q"
Sleep 500ms
