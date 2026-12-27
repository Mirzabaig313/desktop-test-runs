//! The first-run rule: what each answer of the system leads to, and that it keeps every secret of
//! this install and none of an old one, whatever fails and wherever the process ends.

#[cfg(unix)]
mod folder;
mod kills;
mod rule;
mod states;
