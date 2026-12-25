#!/usr/bin/env perl
# Write the manifest of a message base: where TheBat::Read_TBB 0.02 finds each
# message, its size and its flags. That module has the Perl license and is no
# part of ArcForge. It opens the base for writing, so give it a copy.
#
#     perl -I TheBat-Read_TBB-0.02/lib thebat.pl messages.tbb
use strict;
use warnings;
use Digest::SHA;
use TheBat::Read_TBB;

my ($base) = @ARGV;
print <<'ABOUT';
# A synthetic message base of The Bat!, written by research/mailboxes/generate.py with `thebat`.
# TheBat::Read_TBB 0.02 read it; research/mailboxes/thebat.pl wrote this file.
# message NAME OFFSET SIZE FLAGS: D deleted, o read, a answered, P parked, A attachment, F flagged, f forwarded.
ABOUT
printf("file %s %s\n", $base, Digest::SHA->new(256)->addfile($base, 'b')->hexdigest);
my %message;
while (Read_TBB($base, \%message)) {
    printf("message %s %d %d %s\n", $base, $message{tell} + $message{msghead_size}, @message{'size', 'flags'});
}
