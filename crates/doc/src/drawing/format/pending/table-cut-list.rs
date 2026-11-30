//! A table can be a cut list (`"kind": {"cut_list": {"of", "opposite_hand"?, "mass"}}`): the frame
//! members of the drawing's design as cut, with item, quantity, profile, length, end angles,
//! material and mass, read from the design whenever the table is drawn. An older drawing has no cut
//! lists and needs no upgrade step. The last release warns about the newer drawing format, opens
//! what it can read and keeps the rest.
