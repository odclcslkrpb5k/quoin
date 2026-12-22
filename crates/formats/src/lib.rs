//! What Quoin can say about a file from what is inside it, one module for each kind of file. All of
//! it reads files from strangers, and nothing but what it is given (CD-10): the program around it
//! opens the file, and is confined first.

pub mod appimage;
pub mod appstream;
pub mod desktop;
pub mod picture;
