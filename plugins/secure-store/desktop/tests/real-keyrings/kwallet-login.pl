#!/usr/bin/env perl
# Starts KWallet as the sign-in does (`checkPamModule` in its `main.cpp`, 6.13.0): the 56 bytes that
# the sign-in makes of the password come through a pipe, and the environment through a socket that is
# closed at once. The bytes are fixed: they are the key of a test's wallet.
# Usage: kwallet-login.pl <socket path> <program>
use strict;
use warnings;
use Fcntl;
use IO::Socket::UNIX;

my ($path, $program) = @ARGV;
pipe(my $hash, my $hash_to) or die "pipe: $!";
my $listener = IO::Socket::UNIX->new(Local => $path, Listen => 1) or die "no socket: $!";
syswrite($hash_to, 'k' x 56) == 56 or die "write: $!";
close($hash_to);
my $child = fork() // die "fork: $!";
if (!$child) {
  my $client = IO::Socket::UNIX->new(Peer => $path) or die "no connection: $!";
  close($client);
  exit 0;
}
for my $handle ($hash, $listener) { fcntl($handle, F_SETFD, 0) or die "fcntl: $!"; }
exec { $program } $program, '--pam-login', fileno($hash), fileno($listener) or die "exec: $!";
