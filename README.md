# MolAR Builder

MolAR Builder is a clean-room reimplementation of CHARMM-GUI workflows for preparing molecular dynamics simulations in GROMACS. You can build systems from proteins, small-molecule ligands, and lipids in any combination, from a single ligand in solution to a protein–ligand complex embedded in a mixed lipid bilayer.

You can mutate proteins, add post-translational modifications, parameterize ligands, and choose whether to add water and ions. Each build produces a ZIP with coordinates, topology files, and GROMACS inputs for energy minimization and equilibration.

A nominal fee of USD 0.50 per build deters spam and helps cover server costs.

[Open MolAR Builder](https://yesint.github.io/molar_builder_front/)

To prepare systems from an AI assistant or the command line, [install MolAR Builder MCP](https://molar-builder-rust-production-439771002960.europe-west1.run.app/mcp). The [client repository](https://github.com/yesint/molar_builder_mcp) includes the TOML reference, example projects and HTTP API.
