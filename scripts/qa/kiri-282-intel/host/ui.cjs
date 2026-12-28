const build = require('../project/node_modules/.pnpm/esbuild@0.28.2/node_modules/esbuild')
const result = build.buildSync({
  entryPoints: ['entry.tsx'], bundle: true, nodePaths: ['../project/node_modules'],
  jsx: 'automatic', minify: true, define: { 'process.env.NODE_ENV': '"production"' },
  preserveSymlinks: false, outfile: 'ui/entry.js', metafile: true,
})
for (const key of ['VideoTrimPlayer','VideoPlaybackControls','ViewerWindow','frame-session']) {
  const extension = key === 'frame-session' ? 'ts' : 'tsx'
  if (!result.metafile.outputs['ui/entry.js'].inputs['../project/src/windows/'+key+'.'+extension]?.bytesInOutput)
    throw Error('Missing input '+key)
}
