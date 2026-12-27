#!/usr/bin/env perl
# Stands in for the system's journal, whose socket dbus-broker-launch opens at its start: takes every
# message and drops it. Usage: journal.pl <socket path>
use strict;
use warnings;
use IO::Socket::UNIX;
use Socket;

my $socket = IO::Socket::UNIX->new(Type => SOCK_DGRAM, Local => $ARGV[0]) or die "no socket: $!";
while (defined $socket->recv(my $message, 65_536)) { }
