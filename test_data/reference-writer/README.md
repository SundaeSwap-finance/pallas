# Reference writer

`writer` is a Haskell program that writes the records under `../ledger-records`: generated Dijkstra values with the ledger's reading of each, at one ledger commit. `.github/workflows/reference-writer.yml` builds its image at each pin under `../ledger-records`, adding `writer/pins/REV.project` to the build's project settings when that file exists, pushes it when its tag is absent, and requires the records it writes to equal the committed ones. `writer-image.sh REV` prints the image's name, and `docker run --rm IMAGE decode` writes a layer's records.
