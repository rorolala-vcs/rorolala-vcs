# rorolala-dev-daemon-schema

## Introduction

It reads the preference schema `modules/daemon` generates and writes the C table both windows over the daemon include, so a preference is listed and drawn with the sentence the daemon itself holds.

## Boundary

It writes the two headers under `app/daemon-win/src` and `app/daemon-linux/src` and nothing else. It does not own the schema, which is `modules/daemon`'s fields and documentation, nor the windows' drawing, which is theirs. Running the windows is `cargo dev daemon-gui`.
