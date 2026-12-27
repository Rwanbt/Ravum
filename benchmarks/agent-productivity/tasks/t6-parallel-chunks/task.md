# The parallel sum hangs

Usage: `SIZE N1 N2 ...`. The numbers are cut into consecutive chunks of SIZE numbers; one worker
thread per chunk computes the sum of the squares and sends it back over a channel.

Users report that the program never finishes, and that numbers are missing. Fix it, and add the
`max` line.

Rules:
- print `chunk I SUM` for every chunk, in chunk order (I starts at 0);
- the last chunk may have fewer than SIZE numbers and counts like the others;
- then print `total T`, the sum over all chunks;
- then print `max I`, the index of the chunk with the largest sum (the lowest index on a tie);
  when there is no number, print only `total 0`.
