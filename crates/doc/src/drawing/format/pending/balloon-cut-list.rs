//! A balloon can read a cut list: its `parts_list` may name one, and its edge may have no `path`, a
//! frame member of the design itself, which only a cut list numbers. Such a balloon is drawn as a
//! hexagon. An older balloon names a parts list or none, on a placed part, and reads and draws as it
//! did, so there is no upgrade step. The last release warns about the newer drawing format and leaves
//! out a balloon it can't read.
