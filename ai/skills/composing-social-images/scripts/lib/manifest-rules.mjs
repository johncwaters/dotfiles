import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { basename, relative, sep } from 'node:path'
import { findProjectRoot, isGitWorktreeRoot, isLocalPath, isNonemptyString, placements, resolveInsideProjectRoot } from '../../../../lib/capture-files.mjs'

export function isRecord(value) {
    return value !== null && typeof value === 'object' && !Array.isArray(value)
}

function isInsideProjectRoot(manifestDirectory, localPath) {
    try {
        resolveInsideProjectRoot(manifestDirectory, localPath)
        return true
    } catch {
        return false
    }
}

export const maxCodeLines = 12

export const templateKinds = Object.freeze(['hook', 'carousel', 'screenshot', 'stat', 'features', 'code', 'release', 'chart'])

export const chartWordCaps = Object.freeze({ headline: 8, subline: 10, note: 8, label: 3 })

export const chartRefusedSlots = Object.freeze(['eyebrow', 'items', 'highlights', 'code', 'command'])

export function readTemplateKind(templateSource, templatePath) {
    const declaredKind = /<html\b[^>]*\bdata-template\s*=\s*["']?([\w-]+)/i.exec(templateSource)?.[1]
    if (declaredKind) return declaredKind
    const fileNameKind = basename(templatePath, '.html')
    return templateKinds.includes(fileNameKind) ? fileNameKind : undefined
}

function isHighlightList(value) {
    return Array.isArray(value) && value.length >= 1 && value.length <= 6 && value.every((highlight) => {
        if (isNonemptyString(highlight)) return true
        return isRecord(highlight) && Object.keys(highlight).every((name) => ['title', 'detail'].includes(name)) && [highlight.title, highlight.detail].every((text) => isNonemptyString(text) && !/[\r\n]/.test(text))
    })
}

function isStringList(value) {
    return Array.isArray(value) && value.length >= 1 && value.length <= 6 && value.every(isNonemptyString)
}

function countWords(text) {
    return text.trim().split(/\s+/).length
}

function isChartGroupList(value) {
    return Array.isArray(value) && value.length >= 1 && value.length <= 4 && value.every((group) => isRecord(group)
        && Object.keys(group).every((name) => ['label', 'values'].includes(name))
        && isNonemptyString(group.label)
        && Array.isArray(group.values) && group.values.every((barValue) => Number.isFinite(barValue) && barValue >= 0))
}

function buildChartViolations(slots) {
    const violations = chartRefusedSlots.filter((name) => slots[name] !== undefined).map((name) => `chart refuses the ${name} slot; put longer copy in the caption`)
    const hasValidSeries = isStringList(slots.series) && slots.series.length <= 3
    if (!hasValidSeries) violations.push('chart requires 1-3 series names')
    if (!isChartGroupList(slots.groups)) return [...violations, 'chart requires 1-4 groups of { label, values } with finite non-negative values']
    if (hasValidSeries && slots.groups.some((group) => group.values.length !== slots.series.length)) violations.push('every chart group needs one value per series')
    if (slots.groups.every((group) => group.values.every((barValue) => barValue === 0))) violations.push('chart needs at least one nonzero value')
    if (slots.unit !== undefined && !isNonemptyString(slots.unit)) violations.push('unit must be a nonempty string')
    for (const name of ['headline', 'subline', 'note']) {
        if (isNonemptyString(slots[name]) && countWords(slots[name]) > chartWordCaps[name]) violations.push(`chart ${name} exceeds ${chartWordCaps[name]} words; put longer copy in the caption`)
    }
    const labels = [...(hasValidSeries ? slots.series : []), ...slots.groups.map((group) => group.label)]
    for (const label of labels.filter((label) => countWords(label) > chartWordCaps.label)) violations.push(`chart label exceeds ${chartWordCaps.label} words: ${label}`)
    return violations
}

function assertPublishableCodeFile(manifestDirectory, localPath) {
    const projectRoot = findProjectRoot(manifestDirectory)
    const pathFromProjectRoot = relative(projectRoot, resolveInsideProjectRoot(manifestDirectory, localPath))
    const pathSegments = pathFromProjectRoot.split(sep)
    if (pathSegments.includes('.git')) throw new Error(`code file must not be under .git: ${localPath}`)
    if (!isGitWorktreeRoot(projectRoot)) {
        if (pathSegments.some((segment) => segment.startsWith('.'))) throw new Error(`code file must not be a dotfile outside a git repository: ${localPath}`)
        return
    }
    try {
        execFileSync('git', ['--literal-pathspecs', '-C', projectRoot, 'ls-files', '--error-unmatch', '--', pathFromProjectRoot], { stdio: 'ignore' })
    } catch {
        throw new Error(`code file must be tracked by git: ${localPath}`)
    }
}

function validateCodeRange(code, manifestDirectory) {
    if (!isRecord(code) || Object.keys(code).some((name) => !['file', 'startLine', 'endLine'].includes(name)) || !isInsideProjectRoot(manifestDirectory, code.file) || !Number.isSafeInteger(code.startLine) || !Number.isSafeInteger(code.endLine) || code.startLine < 1 || code.endLine < code.startLine) {
        throw new Error('code requires a local file and positive ordered startLine/endLine integers')
    }
    if (code.endLine - code.startLine + 1 > maxCodeLines) throw new Error(`code exceeds the ${maxCodeLines}-line cap`)
    assertPublishableCodeFile(manifestDirectory, code.file)
}

export function readCodeSlot(code, manifestDirectory) {
    validateCodeRange(code, manifestDirectory)
    const fileLines = readFileSync(resolveInsideProjectRoot(manifestDirectory, code.file), 'utf8').split(/\r?\n/)
    if (fileLines.at(-1) === '') fileLines.pop()
    if (code.endLine > fileLines.length) throw new Error(`code endLine exceeds file length: ${code.file}`)
    const excerpt = fileLines.slice(code.startLine - 1, code.endLine).join('\n')
    if (!isNonemptyString(excerpt)) throw new Error('code range must contain text')
    return excerpt
}

function buildShotViolations(shot, manifestDirectory, templateKind) {
    const violations = []
    const slots = shot.vars ?? {}
    if (templateKind !== undefined && !templateKinds.includes(templateKind)) violations.push(`unknown template kind: ${templateKind}`)
    if (shot.source !== undefined && !isNonemptyString(shot.source)) violations.push('source must be a nonempty string')
    if (['stat', 'chart'].includes(templateKind) && !isNonemptyString(shot.source)) violations.push(`${templateKind} requires a cited repo source`)
    if (templateKind === 'chart') violations.push(...buildChartViolations(slots))
    if (slots.code !== undefined) {
        try {
            validateCodeRange(slots.code, manifestDirectory)
        } catch (error) {
            violations.push(error.message)
        }
    }
    if (slots.command !== undefined) {
        if (!isNonemptyString(slots.command) || /\r(?!\n)/.test(slots.command)) violations.push('command must be a nonempty string with explicit newlines')
        if (typeof slots.command === 'string' && slots.command.split(/\r?\n/).length > maxCodeLines) violations.push(`command exceeds the ${maxCodeLines}-line cap`)
    }
    if (slots.code !== undefined && slots.command !== undefined) violations.push('choose code or command, not both')
    if (templateKind === 'code' && slots.code === undefined && slots.command === undefined) violations.push('code template requires code or command')
    if (templateKind === 'carousel' || slots.slideNumber !== undefined || slots.slideCount !== undefined) {
        if (!Number.isSafeInteger(slots.slideNumber) || !Number.isSafeInteger(slots.slideCount) || slots.slideNumber < 1 || slots.slideCount < slots.slideNumber || slots.slideCount > 20) violations.push('slideNumber/slideCount must be ordered integers from 1 to 20')
    }
    if (templateKind === 'features' && (!isStringList(slots.items) || slots.items.length < 2 || slots.items.length > 4)) violations.push('features requires 2-4 items')
    const requiredStringsByTemplateKind = { stat: ['figure', 'label', 'context'], release: ['version', 'date'], features: ['headline'], chart: ['headline'] }
    for (const name of requiredStringsByTemplateKind[templateKind] ?? []) {
        if (!isNonemptyString(slots[name])) violations.push(`${name} must be a nonempty string`)
    }
    if (slots.highlights !== undefined && !isHighlightList(slots.highlights)) violations.push('highlights require 1-6 strings or title/detail objects with nonempty single-line strings')
    if (templateKind === 'release' && !isHighlightList(slots.highlights)) violations.push('release requires 1-6 highlights')
    return violations
}

export function validateManifest(manifest, { manifestDirectory = process.cwd(), templateExists = () => true, readTemplateSource = () => '' } = {}) {
    if (!isRecord(manifest) || !isInsideProjectRoot(manifestDirectory, manifest.brand) || !Array.isArray(manifest.shots) || !manifest.shots.length) {
        throw new Error('manifest requires a local brand path and a nonempty shots array')
    }
    const violations = []
    const outputPaths = new Set()
    for (const [index, shot] of manifest.shots.entries()) {
        const label = `shot ${index + 1}`
        if (!isRecord(shot)) {
            violations.push(`${label}: must be an object`)
            continue
        }
        if (!isNonemptyString(shot.alt)) violations.push(`${label}: alt is required`)
        if (!Object.hasOwn(placements, shot.placement)) violations.push(`${label}: unknown placement: ${shot.placement}`)
        const hasTemplate = isInsideProjectRoot(manifestDirectory, shot.template) && templateExists(shot.template)
        if (!hasTemplate) violations.push(`${label}: missing template: ${shot.template}`)
        const hasContainedOutput = isInsideProjectRoot(manifestDirectory, shot.out) && /\.png$/i.test(shot.out)
        if (!hasContainedOutput) violations.push(`${label}: out must be a local PNG path`)
        const resolvedOutputPath = hasContainedOutput ? resolveInsideProjectRoot(manifestDirectory, shot.out) : shot.out
        if (outputPaths.has(resolvedOutputPath)) violations.push(`${label}: duplicate output: ${shot.out}`)
        outputPaths.add(resolvedOutputPath)
        if (shot.vars !== undefined && !isRecord(shot.vars)) {
            violations.push(`${label}: vars must be an object`)
            continue
        }
        const templateKind = hasTemplate ? readTemplateKind(readTemplateSource(shot.template), shot.template) : undefined
        violations.push(...buildShotViolations(shot, manifestDirectory, templateKind).map((violation) => `${label}: ${violation}`))
        for (const [name, value] of Object.entries(shot.vars ?? {})) {
            const listValidators = { highlights: isHighlightList, groups: isChartGroupList }
            const isValidList = (listValidators[name] ?? isStringList)(value)
            if (!/^[a-z][a-z\d-]*$/i.test(name) || !(name === 'code' || isValidList || ['string', 'number', 'boolean'].includes(typeof value))) {
                violations.push(`${label}: invalid slot: ${name}`)
            }
            if (Array.isArray(value) && !isValidList && name !== 'groups') violations.push(`${label}: ${name} requires 1-6 nonempty strings or valid highlights`)
            if (['image', 'logo'].includes(name) && !isInsideProjectRoot(manifestDirectory, value)) violations.push(`${label}: ${name} must be a local asset path`)
            if (name === 'deviceFrame' && typeof value !== 'boolean') violations.push(`${label}: deviceFrame must be boolean`)
        }
    }
    if (violations.length) throw new Error(violations.join('\n'))
    return manifest
}

export function validateBrand(brand) {
    if (!isRecord(brand)) throw new Error('brand must be an object')
    const colorNames = ['background', 'surface', 'ink', 'accent', 'accentInk']
    if (brand.colors !== undefined) {
        if (!isRecord(brand.colors)) throw new Error('brand.colors must be an object')
        for (const [name, color] of Object.entries(brand.colors)) {
            if (!colorNames.includes(name) || !isNonemptyString(color) || /[;{}]|url\(/i.test(color)) {
                throw new Error(`invalid brand color: ${name}`)
            }
        }
    }
    if (brand.fonts !== undefined) {
        if (!isRecord(brand.fonts)) throw new Error('brand.fonts must be an object')
        for (const [role, font] of Object.entries(brand.fonts)) {
            if (!['display', 'body', 'mono'].includes(role) || !isRecord(font) || !isNonemptyString(font.family) || !Array.isArray(font.files) || !font.files.length || !font.files.every(isLocalPath)) {
                throw new Error(`invalid brand font: ${role}`)
            }
            const weights = String(font.weight).split(' ').map(Number)
            if (!/^(\d{1,4})( \d{1,4})?$/.test(String(font.weight)) || weights.some((weight) => weight < 1 || weight > 1000) || (weights.length === 2 && weights[0] > weights[1])) {
                throw new Error(`invalid brand font weight: ${role}`)
            }
        }
    }
    if (brand.logo !== undefined && !isLocalPath(brand.logo)) throw new Error('brand.logo must be a local asset path')
    return brand
}
