//! A design saves `default_material`, the material a body is made of when it has none of its own
//! and inherits none (`material.default`). An older design has none, so such a body stays
//! Default as before. The last release opens a design with this change with a warning about the
//! newer format and keeps what it can't read; its bodies without a material read Default there.
