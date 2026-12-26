# Add undo to the account replay

The program replays operations given as arguments (`dep:N`, `wd:N`), printing the balance after
each one, then `applied K` and `rejected M`. A withdrawal that would make the balance negative
is rejected.

Add the `undo` operation:
- it reverts the most recent operation that is still applied (rejected operations are never undone);
- it prints the balance like any operation and decreases `applied` by one;
- repeated `undo` goes further back;
- with nothing left to undo it changes nothing and counts as one rejected operation;
- reverting may not be refused: undoing in reverse order can never make the balance negative.
