# Extend the stack calculator

The program evaluates tokens given as arguments on a stack of integers. After each token it prints
the top of the stack; at the end it prints `depth N`. It knows numbers, `+`, `-` and `*`.

Add three operations:
- `/` divides the second value by the top one (integer division, truncated toward zero);
- `dup` pushes a copy of the top value;
- `swap` exchanges the two top values.

Rules:
- an operation without enough values, or a division by zero, prints `error` and leaves the stack
  unchanged;
- a token that is neither a number nor an operation exits with code 1.
