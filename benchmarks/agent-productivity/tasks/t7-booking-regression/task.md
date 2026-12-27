# Room booking broke after a refactoring

The program replays `book:START:END` and `cancel:START:END` operations (hours of one day), one
output line each, then prints `booked N` and `hours H`. It worked before a refactoring; now
several results are wrong. Restore the behaviour.

Rules:
- a booking covers START up to but not including END: two bookings that only touch do not overlap;
- `book` prints `bad` unless 0 <= START < END <= 24, else `busy` if it overlaps an active
  booking, else `ok`;
- `cancel` cancels the active booking with exactly that START and END and prints `cancelled`,
  else prints `none`;
- a cancelled booking frees its hours;
- N and H count active bookings only;
- an unknown operation exits with code 1.
