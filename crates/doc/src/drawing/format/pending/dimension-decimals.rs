//! A drawing can choose how many decimals its new dimensions and hole callouts show when a command
//! doesn't give them (`"dimension_decimals": 0`), from 0 to 6; a template carries it to the drawings
//! made from it. An older drawing has none and keeps 2, as before; each dimension keeps the
//! decimals it was saved with. It needs no upgrade step. The last release warns about the newer
//! drawing format, opens what it can read and keeps the rest.
