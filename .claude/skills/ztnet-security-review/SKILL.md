---
name: ztnet-security-review
description: Review ZTNET-specific security boundaries when changing or reviewing the firewall, trusted networks, router or apps.
---

# ZTNET Security Review

Use the [DotMCP security review](https://github.com/atb00ker/dotmcp/blob/main/development/skills/security-check/SKILL.md) for scope, tools, common checks, severity and follow-up. Ask these questions of the affected areas, and follow each answer into the code.

| Area | Question |
| --- | --- |
| Rules | Does a rule hold for every way an app can start, such as a snap, a Flatpak, D-Bus, autostart, a second version or a shared helper program? What does the window show when it does not? |
| State | Does the screen show what is in force now, read from the kernel or from the open VPN? What does it show after a crash, a flush and a switch to another VPN app? |
| Order | Is there a moment without a filter between the old and the new state, an update of ZTNET included? What holds when the second step fails? |
| Networks | Where do a route, a mask, a gateway, a DNS server and a name come from? What happens with `0.0.0.0/1`, with IPv6 alone, with a second VPN and with a line break? |
| IPv6 | Is each rule the same for IPv6, also when IPv6 arrives later? |
| Trusted networks | Does the check stay outside the tunnel? Does it end after one deadline, without the lock? Does it compare a key and not a text? |
| On and off | Do an off and a pause survive a failed save, a restart and a job that still waits? |
| Others on the device | What can another account on the machine or another Android app read, hold or send? |
| Upstream | Which of upstream's defaults reach our promises, such as intents and logs? What else did a part do that a build leaves out? |
| Automation | Who notices when a scheduled job fails, and does the next run try again? |

A sentence in a guide or a decision record that the code does not keep is a finding. Correct it together with the fix.
