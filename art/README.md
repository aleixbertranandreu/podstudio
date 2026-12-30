# Pictures

Every picture of a headphone in PodStudio is a render of a model we made. `models.py`
builds each shape from maths (spheres, capsules, rounded boxes) with the small toolkit in
`sdf.py`. There are no product photos, scans or files from Apple or Beats, and none can be
added: they're copyrighted.

You need Blender 4.x, and Python with Pillow, fonttools and brotli (the music needs numpy, scipy and ffmpeg). Run from the root of the
repository, after `npm install` in `apps/desktop` (for the Inter font):

```sh
# Device pictures, for the app and the README
blender -b -P art/render.py -- /tmp/renders --px 640
python3 art/export.py /tmp/renders

# README film. About 40 minutes of work for one core per second of film;
# --from and --step split the frames between processes.
blender -b -P art/film.py -- /tmp/film --px 1100 --samples 28
python3 art/hero.py /tmp/film

# The case that opens in the website's film, and the music with its four tracks
blender -b -P art/site.py -- /tmp/site
python3 art/site_export.py /tmp/site
python3 art/tune.py

# README animations (SVG)
python3 art/readme.py
```

To try a change quickly, render one model small:
`blender -b -P art/render.py -- /tmp/renders airpods_pro/bud --px 320 --samples 16`.
