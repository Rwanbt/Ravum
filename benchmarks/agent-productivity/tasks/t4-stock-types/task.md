# Repair the stock program

The program replays stock operations given as arguments: `add:NAME:N`, `take:NAME:N`, `show:NAME`.
`find` now returns an optional index and the quantity field of `Item` is now `qty`, but the
callers were not updated; the program no longer compiles.

Rules (each operation prints one line):
- `add` creates the item if needed, adds N and prints `NAME qty`;
- `take` of an unknown item prints `unknown NAME` and does not create it;
- `take` of more than the available quantity prints `short NAME qty` and changes nothing;
- otherwise `take` removes N and prints `NAME qty`;
- `show` prints `NAME qty`, with 0 for an unknown item;
- an unknown operation exits with code 1.
