# Migrate the account records

The program loads account records given as arguments and prints them. It only understands the
old format. Migrate its data model to the current one.

Record formats:
- `v1:NAME:EUROS` (old, whole euros; 1 euro = 100 cents);
- `v2:NAME:CENTS`;
- `v3:NAME:CENTS:TIER`.

Rules:
- print one line `NAME;CENTS;TIER` per account, then `total CENTS`;
- for v1 and v2, TIER is `gold` when CENTS is at least 10000, else `std`;
- a v3 record keeps its own TIER, whatever its amount;
- a later record with the same name replaces the earlier one (whatever their versions); accounts
  keep the order in which their names first appeared;
- any other record exits with code 1 and prints nothing.
