# Cart total is wrong

The program prices a cart. Each argument is `quantity:unit_price` (integers, cents).
It prints four lines: subtotal, discount, shipping, total.

Rules:
- the discount is 10 % of the subtotal (integer division) when the subtotal is at least 10000, else 0;
- shipping is 500 when the amount after discount is below 9500, else 0;
- total = subtotal - discount + shipping.

Users report wrong totals. Fix the program.
