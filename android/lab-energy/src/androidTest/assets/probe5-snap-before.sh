# Probes 5 and 6, one arm, after probe3-before-window.sh (which started the rails trace and waited):
# the "before" CPU snapshot, the last thing before the window. There is no scheduling trace in
# these probes; probe4-0-snapshot.sh defines snapshot_cpu.
snapshot_cpu before
