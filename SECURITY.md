# Reporting a security problem

Two ways, both private:

- write to **security@framebind.dev**, or
- use "Report a vulnerability" on the Security tab of [the repository](https://github.com/Framebind/Framebind/security).

Please do not open a public issue, a discussion or a pull request about it.

## What to write

- The part it is in: the crate, the plugin or the script, and its version or commit.
- The platform and its version.
- What an attacker needs, and what they get.
- The steps or the smallest code that shows it. A file that crashes a decoder is welcome as an attachment.
- Whether other people know about it, and whether you want to be named.

Leave out real passwords, keys and personal data. Email is not encrypted from end to end. If the details are too sensitive for it, use the form on GitHub.

## What you can expect

- **Within 7 days** a person answers you.
- **Within 14 days** you are told whether we see the same problem, and if we do not agree that it is one, why.
- While a fix is being made you can ask how it stands, and you can try it before it is released if you like.
- The fix is released with a note in the changelog that says what was wrong and which versions had it. You are named there if you want to be.
- We ask you to keep the details private until that release, and **for at most 90 days** after your report. After that you are free to publish them, fixed or not.

## Which versions get fixes

The newest release. Before 1.0 there are no older lines that are kept up.

## What counts

[`docs/security.md`](docs/security.md) says what Framebind protects, against whom, and what it cannot protect. A way around a protection on that page is a security problem. A limit that the page states is known, but a better answer to it is welcome as an issue.

A problem in an app built with Framebind goes to the people who make that app. If you are not sure where it belongs, write to us.
