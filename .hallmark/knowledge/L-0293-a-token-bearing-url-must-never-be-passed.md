---
id: L-0293
kind: rule
scope: ["src/web/**"]
lens: security_tenancy
source: ["H-0087/F1"]
status: accepted
used: 0
---
# A token-bearing URL must never be passed in argv to a browser opener; write a 0600 redirect page and open its path instead.

Process arguments of xdg-open, gio and the browser are readable by other local users through /proc/<pid>/cmdline, so a token in the launch URL is a credential leak on shared machines. The page that carries the token should be created with create_new at mode 0600 and then opened by path. Check any new launch or opener call in the web module for token material in its arguments.
