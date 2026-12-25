import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import { copyFileSync, mkdirSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'

const rendererPath = fileURLToPath(new URL('../scripts/render.mjs', import.meta.url))
const templatesDirectory = fileURLToPath(new URL('../templates/', import.meta.url))

function createProject(context, { brand = {}, templateName = 'hook.html', vars }) {
    const projectDirectory = mkdtempSync(join(tmpdir(), 'check-manifest-'))
    context.after(() => rmSync(projectDirectory, { recursive: true, force: true }))
    execFileSync('git', ['init', '--quiet', projectDirectory])
    mkdirSync(join(projectDirectory, 'templates'))
    copyFileSync(join(templatesDirectory, templateName), join(projectDirectory, 'templates', templateName))
    writeFileSync(join(projectDirectory, 'brand.json'), JSON.stringify(brand))
    const shot = { alt: 'A hook.', out: 'out/hook.png', placement: 'landscape', vars, template: `templates/${templateName}` }
    writeFileSync(join(projectDirectory, 'manifest.json'), JSON.stringify({ brand: 'brand.json', shots: [shot] }))
    return projectDirectory
}

function runCheck(projectDirectory) {
    return spawnSync(process.execPath, [rendererPath, '--manifest', join(projectDirectory, 'manifest.json'), '--check'], { encoding: 'utf8' })
}

test('the browserless check names vars no element shows and writes nothing', (context) => {
    const projectDirectory = createProject(context, { vars: { headline: 'Keep a habit', figure: '12' } })
    const filesBefore = readdirSync(projectDirectory)
    const check = runCheck(projectDirectory)
    assert.equal(check.status, 0, check.stderr)
    assert.match(check.stdout, /filled slots: headline\n/)
    assert.match(check.stdout, /not shown: figure\n/)
    assert.deepEqual(readdirSync(projectDirectory), filesBefore)
})

test('the browserless check exits nonzero and names every missing asset', (context) => {
    const brand = { fonts: { body: { family: 'Example', files: ['absent.woff2'], weight: 400 } } }
    const check = runCheck(createProject(context, { brand, vars: { headline: 'Keep a habit', image: 'absent.png' } }))
    assert.equal(check.status, 1)
    assert.match(check.stderr, /missing asset: absent\.woff2\nout\/hook\.png: missing asset: absent\.png/)
})

test('the browserless check refuses text where the template draws a list', (context) => {
    const check = runCheck(createProject(context, { templateName: 'carousel.html', vars: { slideNumber: 1, slideCount: 2, items: 'Only text' } }))
    assert.equal(check.status, 1)
    assert.match(check.stderr, /items fills a list/)
})
