import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { getPlacement, resolveInsideProjectRoot } from '../../../../lib/capture-files.mjs'
import { isRecord, readCodeSlot, validateBrand } from './manifest-rules.mjs'
import { buildCssVariables, getRenderScale, isVectorImageSource, maxImageUpscale, parsePngSize, readManifest, resolveAssetUrl } from '../render.mjs'

function readOrRefuse(refusals, label, read) {
    try {
        return read()
    } catch (error) {
        refusals.push(label ? `${label}: ${error.message}` : error.message)
        return undefined
    }
}

function readTemplateElements(templateSource) {
    const markup = templateSource.replace(/<!--[\s\S]*?-->|<(style|script)\b[\s\S]*?<\/\1>/gi, '')
    const readNames = (attribute) => new Set([...markup.matchAll(new RegExp(`\\b${attribute}\\s*=\\s*["']?([\\w-]+)`, 'g'))].map((match) => match[1]))
    const hasAttribute = (attribute) => new RegExp(`\\b${attribute}\\b`).test(markup)
    const listSlots = readNames('data-slot-list')
    return {
        listSlots,
        slots: new Set([...readNames('data-slot'), ...listSlots]),
        varsReadByElement: new Set([
            'deviceFrame',
            ...(hasAttribute('data-slot-code') ? ['code', 'command'] : []),
            ...(hasAttribute('data-slot-chart') ? ['groups', 'unit'] : []),
            ...(hasAttribute('data-carousel-progress') ? ['slideNumber', 'slideCount'] : []),
            ...(hasAttribute('data-swipe-cue') ? ['slideNumber'] : []),
        ]),
    }
}

function readPngSize(assetFilePath) {
    try {
        return parsePngSize(readFileSync(assetFilePath))
    } catch {
        return undefined
    }
}

function describeImage(manifestDirectory, assetPath, scale) {
    const assetFilePath = resolveInsideProjectRoot(manifestDirectory, assetPath)
    if (isVectorImageSource(assetPath)) return `${assetPath}: vector, any size`
    const pngSize = readPngSize(assetFilePath)
    if (!pngSize) return `${assetPath}: not a PNG, pixel size not read`
    const { width, height } = pngSize
    const toLargestCssSize = (pixels) => Math.floor(pixels * maxImageUpscale / scale)
    return `${assetPath}: ${width}x${height}, draw at most ${toLargestCssSize(width)}x${toLargestCssSize(height)} CSS px`
}

function describeCode(excerpt) {
    const codeLines = excerpt.split(/\r?\n/)
    return `code: ${codeLines.length} lines, longest ${Math.max(...codeLines.map((line) => line.length))} characters`
}

function describeSlots(slots, shotVars, elements) {
    const filledSlots = [...elements.slots].filter((name) => ![undefined, ''].includes(slots[name]))
    const emptySlots = [...elements.slots].filter((name) => !filledSlots.includes(name))
    const unusedVars = Object.keys(shotVars).filter((name) => !elements.slots.has(name) && !elements.varsReadByElement.has(name))
    return [
        `filled slots: ${filledSlots.join(', ') || 'none'}`,
        ...(emptySlots.length ? [`slots left empty: ${emptySlots.join(', ')}`] : []),
        ...(unusedVars.length ? [`vars with no element, so not shown: ${unusedVars.join(', ')}`] : []),
    ]
}

function refuseTextInListSlots(slots, elements, label, refusals) {
    for (const name of elements.listSlots) {
        if (slots[name] !== undefined && !Array.isArray(slots[name])) refusals.push(`${label}: ${name} fills a list, so it must be an array`)
    }
}

function describeShot(shot, brand, manifestDirectory, refusals) {
    const placement = getPlacement(shot.placement)
    const scale = getRenderScale(placement)
    const { top, right, bottom, left } = placement.safeInsets
    const slots = { ...(brand.logo ? { logo: brand.logo } : {}), ...shot.vars }
    const elements = readTemplateElements(readFileSync(resolveInsideProjectRoot(manifestDirectory, shot.template), 'utf8'))
    refuseTextInListSlots(slots, elements, shot.out, refusals)
    const images = ['image', 'logo'].filter((name) => slots[name]).map((name) => readOrRefuse(refusals, shot.out, () => {
        resolveAssetUrl(manifestDirectory, slots[name])
        return elements.slots.has(name) ? describeImage(manifestDirectory, slots[name], scale) : undefined
    }))
    const excerpt = slots.code ? readOrRefuse(refusals, shot.out, () => readCodeSlot(slots.code, manifestDirectory)) : slots.command
    const details = [
        `CSS px: canvas ${placement.width / scale}x${placement.height / scale}, safe insets ${[top, right, bottom, left].map((inset) => inset / scale).join(' ')}, smallest text ${placement.minTextPx / scale}`,
        ...describeSlots(slots, shot.vars ?? {}, elements),
        ...images.filter(Boolean),
        ...(excerpt ? [describeCode(excerpt)] : []),
    ]
    return [`${shot.out}: ${shot.placement}`, ...details.map((detail) => `  ${detail}`)]
}

function describeFonts(brand, manifestDirectory, refusals) {
    const variables = buildCssVariables(brand, getPlacement('landscape'))
    return Object.entries(brand.fonts ?? {}).map(([role, font]) => {
        for (const file of font.files) readOrRefuse(refusals, undefined, () => resolveAssetUrl(manifestDirectory, file))
        return `${role} font: ${font.family}, weight variable ${variables[`--brand-${role}-weight`]}`
    })
}

export function checkManifest(manifestPath) {
    const manifestDirectory = dirname(resolve(manifestPath))
    const refusals = []
    const manifestSource = JSON.parse(readFileSync(manifestPath, 'utf8'))
    const manifest = readOrRefuse(refusals, undefined, () => readManifest(manifestPath))
    const brandPath = isRecord(manifestSource) ? manifestSource.brand : undefined
    const brand = readOrRefuse(refusals, 'brand', () => validateBrand(JSON.parse(readFileSync(resolveInsideProjectRoot(manifestDirectory, brandPath), 'utf8'))))
    if (refusals.length) throw new Error(refusals.join('\n'))
    const report = [
        ...describeFonts(brand, manifestDirectory, refusals),
        ...manifest.shots.flatMap((shot) => describeShot(shot, brand, manifestDirectory, refusals)),
    ]
    if (refusals.length) throw new Error(refusals.join('\n'))
    return report
}
