#!/usr/bin/env perl
# Starts a program with a listening Unix socket as its descriptor 3, the way systemd hands one over.
# Usage: with-socket.pl <socket path> <program> [argument ...]
use strict;
use warnings;
use Fcntl;
use IO::Socket::UNIX;
use POSIX ();

my ($path, @program) = @ARGV;
my $socket = IO::Socket::UNIX->new(Local => $path, Listen => 128) or die "no socket: $!";
if (fileno($socket) != 3) { POSIX::dup2(fileno($socket), 3) // die "dup2: $!"; }
open(my $passed, '+<&=', 3) or die "descriptor 3: $!";
fcntl($passed, F_SETFD, 0) or die "fcntl: $!";
$ENV{LISTEN_FDS} = 1;
$ENV{LISTEN_PID} = $$;
exec { $program[0] } @program or die "exec: $!";
