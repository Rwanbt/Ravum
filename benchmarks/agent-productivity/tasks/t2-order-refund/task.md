# Finish the refund support

The program replays order events given as arguments (`pay:N`, `ship`, `cancel`, `refund`)
and prints the state after each one. A `Refunded` state and a `Refund` event were added to the
types but the rest of the program was not updated; it no longer compiles.

Rules:
- `refund` turns a paid or shipped order into `refunded N` (N = paid amount);
- `refund` on a created or cancelled order changes nothing;
- a refunded order never changes again;
- every other transition keeps its current behaviour;
- an unknown event exits with code 1.
