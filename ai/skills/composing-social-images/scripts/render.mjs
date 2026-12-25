#!/usr/bin/env node
import { existsSync, lstatSync, mkdirSync, readFileSync, realpathSync } from 'node:fs'
import { basename, dirname, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'
import { parseArgs } from 'node:util'
import { escapeHtml, findProjectRoot, getPlacement, isNonemptyString, placements, resolveInsideProjectRoot, writeFileRefusingSymlink } from '../../../lib/capture-files.mjs'
import { launchCaptureBrowser } from '../../../lib/headless-chrome.mjs'
import { checkManifest } from './lib/check-manifest.mjs'
import { fitCopy } from './lib/fit-copy.mjs'
import { isRecord, maxCodeLines, readCodeSlot, readTemplateKind, validateBrand, validateManifest } from './lib/manifest-rules.mjs'

export { findProjectRoot, getPlacement, placements, resolveInsideProjectRoot }
export { chartRefusedSlots, chartWordCaps, maxCodeLines, readCodeSlot, readTemplateKind, templateKinds, validateBrand, validateManifest } from './lib/manifest-rules.mjs'

async function launchBrowser() {
    const { chromium } = await import('playwright-core')
    return launchCaptureBrowser(chromium)
}

export const minScreenshotCoverage = 0.75

export const maxImageUpscale = 1.25

export function isVectorImageSource(source) {
    return /^data:image\/svg\+xml[;,]/i.test(source) || /\.svgz?(?:[?#]|$)/i.test(source)
}

export function calculateImageUpscale({ width, height, naturalWidth, naturalHeight, deviceScaleFactor, objectFit = 'fill', transformScaleX = 1, transformScaleY = 1, isVector = false }) {
    if (isVector) return 1
    if (![naturalWidth, naturalHeight, deviceScaleFactor].every((value) => Number.isFinite(value) && value > 0)) return Infinity
    const widthRatio = width / naturalWidth
    const heightRatio = height / naturalHeight
    const containedRatio = Math.min(widthRatio, heightRatio)
    const uniformRatio = { contain: containedRatio, cover: Math.max(widthRatio, heightRatio), none: 1, 'scale-down': Math.min(1, containedRatio) }[objectFit]
    return deviceScaleFactor * Math.max((uniformRatio ?? widthRatio) * transformScaleX, (uniformRatio ?? heightRatio) * transformScaleY)
}

export function fitCodeFont({ lineWidths, availableWidth, fontSize, minFontSize }) {
    const longestLineWidth = Math.max(0, ...lineWidths)
    const requiredFontSize = longestLineWidth > 0 ? fontSize * availableWidth / longestLineWidth : fontSize
    const fittedFontSize = Math.max(minFontSize, Math.min(fontSize, requiredFontSize))
    return { fontSize: fittedFontSize, fits: availableWidth > 0 && longestLineWidth * fittedFontSize / fontSize <= availableWidth + .01 }
}

export function getRenderScale(placement) {
    return placement.width % 2 || placement.height % 2 ? 1 : 2
}

export function buildCssVariables(brand, placement, scale = getRenderScale(placement)) {
    validateBrand(brand)
    const variables = {
        '--canvas-width': `${placement.width / scale}px`,
        '--canvas-height': `${placement.height / scale}px`,
        '--min-text-size': `${placement.minTextPx / scale}px`,
    }
    for (const [side, inset] of Object.entries(placement.safeInsets)) variables[`--safe-${side}`] = `${inset / scale}px`
    for (const [name, color] of Object.entries(brand.colors ?? {})) {
        const tokenName = name.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`)
        variables[`--brand-${tokenName}`] = color
    }
    for (const [role, font] of Object.entries(brand.fonts ?? {})) {
        variables[`--brand-${role}-family`] = JSON.stringify(font.family)
        const [lightestWeight, heaviestWeight = lightestWeight] = String(font.weight).split(' ').map(Number)
        variables[`--brand-${role}-weight`] = String(Math.min(Math.max(400, lightestWeight), heaviestWeight))
    }
    return variables
}

export function parsePngSize(bytes) {
    const header = Buffer.from(bytes)
    const signature = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10])
    if (header.length < 33 || !header.subarray(0, 8).equals(signature) || header.readUInt32BE(8) !== 13 || header.toString('ascii', 12, 16) !== 'IHDR') {
        throw new Error('invalid PNG IHDR header')
    }
    const width = header.readUInt32BE(16)
    const height = header.readUInt32BE(20)
    if (!width || !height) throw new Error('PNG dimensions must be positive')
    return { width, height }
}

export function buildPngViolations(bytes, placement, label = 'PNG') {
    const violations = []
    try {
        const { width, height } = parsePngSize(bytes)
        if (width !== placement.width || height !== placement.height) {
            violations.push(`${label}: ${width}x${height}, expected ${placement.width}x${placement.height}`)
        }
    } catch (error) {
        violations.push(`${label}: ${error.message}`)
    }
    if (bytes.length > placement.maxBytes) violations.push(`${label}: ${bytes.length} bytes exceeds ${placement.maxBytes}`)
    return violations
}

export function renderContactSheet(altTextByFileName, title) {
    const cells = Object.entries(altTextByFileName).map(([fileName, altText]) =>
        `<figure><img src="${escapeHtml(encodeURIComponent(fileName))}" alt="${escapeHtml(altText)}"><figcaption><code>${escapeHtml(fileName)}</code><p>${escapeHtml(altText)}</p></figcaption></figure>`)
    const styles = 'body{font:14px -apple-system,sans-serif;margin:24px;background:#f6f8fa}main{display:flex;flex-wrap:wrap;gap:24px;align-items:flex-start}figure{margin:0;padding:12px;background:#fff;border:1px solid #d0d7de;width:420px}img{width:100%;display:block}code{font:11px ui-monospace,monospace;color:#59636e}'
    return `<!doctype html><html><head><meta charset="utf-8"><title>${escapeHtml(title)}</title><style>${styles}</style></head><body><h1>${escapeHtml(title)}</h1><main>${cells.join('')}</main></body></html>`
}

export function writeAltTextAndSheet(outputDirectory, renderedAltTextByFileName, { sheetTitle, renderedSourcesByFileName = {} } = {}) {
    const sourcesPath = resolve(outputDirectory, 'sources.json')
    const altTextPath = resolve(outputDirectory, 'alt.json')
    const previewPath = resolve(outputDirectory, 'preview.html')
    for (const outputFilePath of [altTextPath, previewPath, sourcesPath]) {
        if (lstatSync(outputFilePath, { throwIfNoEntry: false })?.isSymbolicLink()) throw new Error(`refusing to write through symlink: ${outputFilePath}`)
    }
    const previousAltTextByFileName = existsSync(altTextPath) ? JSON.parse(readFileSync(altTextPath, 'utf8')) : {}
    if (!isRecord(previousAltTextByFileName)) throw new Error(`${altTextPath} must hold an object`)
    const altTextByFileName = { ...previousAltTextByFileName, ...renderedAltTextByFileName }
    const previousSourcesByFileName = existsSync(sourcesPath) ? JSON.parse(readFileSync(sourcesPath, 'utf8')) : {}
    if (!isRecord(previousSourcesByFileName)) throw new Error(`${sourcesPath} must hold an object`)
    const sourcesByFileName = { ...previousSourcesByFileName, ...renderedSourcesByFileName }
    for (const fileName of Object.keys(renderedAltTextByFileName)) {
        if (!Object.hasOwn(renderedSourcesByFileName, fileName)) delete sourcesByFileName[fileName]
    }
    writeFileRefusingSymlink(sourcesPath, `${JSON.stringify(sourcesByFileName, null, 2)}\n`)
    writeFileRefusingSymlink(altTextPath, `${JSON.stringify(altTextByFileName, null, 2)}\n`)
    if (sheetTitle) writeFileRefusingSymlink(previewPath, renderContactSheet(altTextByFileName, sheetTitle))
}

export function resolveAssetUrl(manifestDirectory, assetPath) {
    const absolutePath = resolveInsideProjectRoot(manifestDirectory, assetPath)
    if (!existsSync(absolutePath)) throw new Error(`missing asset: ${assetPath}`)
    return pathToFileURL(absolutePath).href
}

async function preparePage(page, { brand, placement, scale, manifestDirectory, shot, safeZones }) {
    const fonts = Object.values(brand.fonts ?? {}).map((font) => ({
        ...font,
        urls: font.files.map((file) => resolveAssetUrl(manifestDirectory, file)),
    }))
    const slots = { ...shot.vars }
    if (slots.code) slots.code = readCodeSlot(slots.code, manifestDirectory)
    if (slots.command) slots.code = slots.command
    if (!Object.hasOwn(slots, 'logo') && brand.logo) slots.logo = brand.logo
    for (const name of ['image', 'logo']) {
        if (slots[name]) slots[name] = resolveAssetUrl(manifestDirectory, slots[name])
    }
    await page.evaluate(({ variables, fonts, slots, safeZones }) => {
        for (const [name, value] of Object.entries(variables)) {
            if (name.startsWith('--brand-') && !name.endsWith('-family') && !name.endsWith('-weight') && !CSS.supports('color', value)) {
                throw new Error(`invalid brand color: ${name}=${value}`)
            }
            document.documentElement.style.setProperty(name, value)
        }
        const fontStyles = document.createElement('style')
        fontStyles.textContent = fonts.map((font) => `@font-face{font-family:${JSON.stringify(font.family)};src:${font.urls.map((url) => `url(${JSON.stringify(url)})`).join(',')};font-weight:${font.weight};font-style:normal;font-display:block;}`).join('\n')
        document.head.append(fontStyles)
        document.documentElement.dataset.deviceFrame = String(slots.deviceFrame === true)
        for (const element of document.querySelectorAll('[data-slot]')) {
            const value = slots[element.dataset.slot]
            if (element instanceof HTMLImageElement) {
                if (!value) {
                    element.remove()
                    continue
                }
                element.src = String(value)
                continue
            }
            element.textContent = value === undefined ? '' : String(value)
        }
        for (const element of document.querySelectorAll('[data-slot-list]')) {
            const items = slots[element.dataset.slotList] ?? []
            element.replaceChildren(...items.map((item) => {
                const listItem = document.createElement('li')
                if (typeof item === 'object') {
                    const title = document.createElement('strong')
                    const detail = document.createElement('span')
                    title.textContent = item.title
                    detail.textContent = item.detail
                    listItem.append(title, detail)
                    return listItem
                }
                listItem.textContent = item
                return listItem
            }))
        }
        for (const element of document.querySelectorAll('[data-slot-code]')) element.textContent = slots.code ?? ''
        for (const element of document.querySelectorAll('[data-slot-chart]')) {
            const groups = slots.groups ?? []
            const largestValue = Math.max(0, ...groups.flatMap((group) => group.values))
            element.replaceChildren(...groups.map((group) => {
                const groupElement = document.createElement('div')
                groupElement.className = 'chart-group'
                const groupLabel = document.createElement('p')
                groupLabel.className = 'chart-label'
                groupLabel.textContent = group.label
                const bars = document.createElement('div')
                bars.className = 'chart-bars'
                bars.append(...group.values.map((barValue, seriesIndex) => {
                    const row = document.createElement('div')
                    row.className = 'chart-row'
                    row.dataset.series = String(seriesIndex + 1)
                    row.style.setProperty('--bar-fraction', String(largestValue ? barValue / largestValue : 0))
                    const bar = document.createElement('span')
                    bar.className = 'chart-bar'
                    const valueLabel = document.createElement('span')
                    valueLabel.className = 'chart-value'
                    valueLabel.textContent = slots.unit ? `${barValue} ${slots.unit}` : String(barValue)
                    row.append(bar, valueLabel)
                    return row
                }))
                groupElement.append(groupLabel, bars)
                return groupElement
            }))
        }
        for (const element of document.querySelectorAll('[data-carousel-progress]')) {
            element.replaceChildren(...Array.from({ length: slots.slideCount ?? 0 }, (_, index) => {
                const dot = document.createElement('span')
                dot.dataset.active = String(index + 1 === slots.slideNumber)
                return dot
            }))
        }
        for (const element of document.querySelectorAll('[data-swipe-cue]')) element.hidden = slots.slideNumber !== 1
        if (!safeZones) return
        for (const side of ['top', 'right', 'bottom', 'left']) {
            const overlay = document.createElement('div')
            const isHorizontal = ['top', 'bottom'].includes(side)
            Object.assign(overlay.style, {
                position: 'fixed', background: '#d946ef38', pointerEvents: 'none', zIndex: '2147483647',
                [side]: '0', [isHorizontal ? 'left' : 'top']: '0',
                width: isHorizontal ? '100%' : `var(--safe-${side})`,
                height: isHorizontal ? `var(--safe-${side})` : '100%',
            })
            document.body.append(overlay)
        }
    }, { variables: buildCssVariables(brand, placement, scale), fonts, slots, safeZones })
}

async function fitCodeSlots(page, placement, scale) {
    const measurements = await page.evaluate(() => [...document.querySelectorAll('[data-slot-code]')].filter((element) => element.textContent.trim()).map((element) => {
        Object.assign(element.style, { whiteSpace: 'pre', overflowWrap: 'normal', wordBreak: 'normal', hyphens: 'none', textWrap: 'nowrap' })
        const style = getComputedStyle(element)
        const lineWidths = []
        let offset = 0
        for (const line of element.textContent.split('\n')) {
            const range = document.createRange()
            if (element.firstChild) {
                range.setStart(element.firstChild, offset)
                range.setEnd(element.firstChild, offset + line.length)
            }
            lineWidths.push(range.getBoundingClientRect().width)
            offset += line.length + 1
        }
        return { lineWidths, availableWidth: element.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight), fontSize: parseFloat(style.fontSize) }
    }))
    const fittedFonts = measurements.map((measurement) => fitCodeFont({ ...measurement, minFontSize: placement.minTextPx / scale }))
    await page.evaluate((fittedFonts) => {
        [...document.querySelectorAll('[data-slot-code]')].filter((element) => element.textContent.trim()).forEach((element, index) => {
            element.style.fontSize = `${fittedFonts[index].fontSize}px`
        })
    }, fittedFonts)
    return fittedFonts.flatMap((font) => font.fits ? [] : [`code cannot fit without text below the ${placement.minTextPx}px placement minimum; add explicit newlines`])
}

async function fitPage(page, placement, scale) {
    const codeViolations = await fitCodeSlots(page, placement, scale)
    await fitCopy(page)
    return codeViolations
}

export function buildScreenshotCoverageViolations(images, placement, scale) {
    const largestImage = images.reduce((largest, image) => (largest && largest.renderedArea >= image.renderedArea ? largest : image), undefined)
    if (!largestImage) return []
    const imageAspect = largestImage.naturalWidth / largestImage.naturalHeight
    const safeWidth = placement.width - placement.safeInsets.left - placement.safeInsets.right
    const safeHeight = placement.height - placement.safeInsets.top - placement.safeInsets.bottom
    const safeAspect = safeWidth / safeHeight
    const reachableArea = safeWidth * safeHeight * Math.min(imageAspect / safeAspect, safeAspect / imageAspect)
    const coverageOfReachable = images.reduce((coveredArea, image) => coveredArea + image.renderedArea, 0) * scale * scale / reachableArea
    if (coverageOfReachable >= minScreenshotCoverage) return []
    return [`screenshot covers ${Math.round(coverageOfReachable * 100)}% of the safe area its aspect ratio can fill, under ${minScreenshotCoverage * 100}%; give the UI the canvas with templates/window.html`]
}

export async function collectPageViolations(page, placement, scale, templateKind) {
    const inspection = await page.evaluate(async ({ minTextPx, scale, safeInsets, maxCodeLines, isCopyFree }) => {
        const violations = []
        const images = []
        await document.fonts.ready
        for (const font of document.fonts) {
            if (font.status === 'error') violations.push(`font failed to load: ${font.family}`)
        }
        for (const image of document.images) {
            try {
                await image.decode()
                if (!image.naturalWidth) violations.push(`image failed to load: ${image.src}`)
            } catch {
                violations.push(`image failed to load: ${image.src}`)
            }
            const rectangle = image.getBoundingClientRect()
            if (!rectangle.width || !rectangle.height) continue
            const style = getComputedStyle(image)
            const horizontalInsets = parseFloat(style.paddingLeft) + parseFloat(style.paddingRight) + parseFloat(style.borderLeftWidth) + parseFloat(style.borderRightWidth)
            const verticalInsets = parseFloat(style.paddingTop) + parseFloat(style.paddingBottom) + parseFloat(style.borderTopWidth) + parseFloat(style.borderBottomWidth)
            const width = parseFloat(style.width) - (style.boxSizing === 'border-box' ? horizontalInsets : 0)
            const height = parseFloat(style.height) - (style.boxSizing === 'border-box' ? verticalInsets : 0)
            images.push({ source: image.currentSrc || image.src, renderedArea: rectangle.width * rectangle.height, width, height, naturalWidth: image.naturalWidth, naturalHeight: image.naturalHeight, objectFit: style.objectFit, deviceScaleFactor: scale, transformScaleX: rectangle.width / (width + horizontalInsets), transformScaleY: rectangle.height / (height + verticalInsets) })
        }
        for (const element of document.querySelectorAll('[data-slot-code]')) {
            if (!element.textContent.trim()) continue
            const style = getComputedStyle(element)
            const lineHeight = parseFloat(style.lineHeight)
            const lineCount = Math.max(0, Math.ceil((element.scrollHeight - parseFloat(style.paddingTop) - parseFloat(style.paddingBottom) - 1) / lineHeight))
            if (!Number.isFinite(lineCount) || lineCount > maxCodeLines) violations.push(`code exceeds the ${maxCodeLines}-line cap after wrapping`)
            if (element.scrollWidth > element.clientWidth + 1) violations.push('code overflows its container; add explicit newlines')
        }
        const textWalker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT)
        while (textWalker.nextNode()) {
            const node = textWalker.currentNode
            const text = node.textContent.trim()
            if (!text || ['SCRIPT', 'STYLE', 'NOSCRIPT'].includes(node.parentElement.tagName)) continue
            const style = getComputedStyle(node.parentElement)
            if (style.visibility !== 'visible') continue
            let hasHiddenAncestor = false
            for (let ancestor = node.parentElement; ancestor; ancestor = ancestor.parentElement) {
                const ancestorStyle = getComputedStyle(ancestor)
                if (ancestorStyle.display === 'none' || Number(ancestorStyle.opacity) === 0 || ancestorStyle.contentVisibility === 'hidden') {
                    hasHiddenAncestor = true
                    break
                }
            }
            if (hasHiddenAncestor) continue
            const range = document.createRange()
            range.selectNodeContents(node)
            const hasRenderedBox = [...range.getClientRects()].some((rectangle) => rectangle.width > 0 && rectangle.height > 0)
            if (!hasRenderedBox) continue
            if (isCopyFree) {
                violations.push(`copy-free placement shows text; the platform prints the title: ${text}`)
                continue
            }
            for (const rectangle of range.getClientRects()) {
                if (rectangle.left * scale < safeInsets.left - 1 || rectangle.right * scale > innerWidth * scale - safeInsets.right + 1 || rectangle.top * scale < safeInsets.top - 1 || rectangle.bottom * scale > innerHeight * scale - safeInsets.bottom + 1) {
                    violations.push(`text outside safe insets: ${text}`)
                    break
                }
            }
            const outputFontSize = parseFloat(style.fontSize) * scale
            if (outputFontSize < minTextPx) violations.push(`text too small (${outputFontSize}px < ${minTextPx}px): ${text}`)
        }
        const pendingRoots = isCopyFree ? [document] : []
        while (pendingRoots.length) {
            const root = pendingRoots.pop()
            const shadowRootTexts = root === document ? [] : [...root.childNodes].filter((node) => node.nodeType === Node.TEXT_NODE).map((node) => node.textContent.trim())
            for (const text of shadowRootTexts.filter(Boolean)) violations.push(`copy-free placement shows text; the platform prints the title: ${text}`)
            for (const element of root.querySelectorAll('*')) {
                if (element.shadowRoot) pendingRoots.push(element.shadowRoot)
                if (!element.checkVisibility({ opacityProperty: true, visibilityProperty: true, contentVisibilityAuto: true })) continue
                const ownShadowTexts = root === document || ['STYLE', 'SCRIPT', 'NOSCRIPT'].includes(element.tagName) ? [] : [...element.childNodes].filter((node) => node.nodeType === Node.TEXT_NODE).map((node) => node.textContent.trim())
                const pseudoTexts = ['::before', '::after'].map((pseudoElement) => getComputedStyle(element, pseudoElement).content).filter((content) => /"[^"]+"|'[^']+'|counter|attr\(/.test(content.replace(/url\([^)]*\)/g, '')))
                const fieldTexts = ['INPUT', 'TEXTAREA', 'SELECT'].includes(element.tagName) ? [element.value, element.placeholder].filter((fieldText) => typeof fieldText === 'string').map((fieldText) => fieldText.trim()) : []
                for (const text of [...ownShadowTexts, ...pseudoTexts, ...fieldTexts].filter(Boolean)) violations.push(`copy-free placement shows text; the platform prints the title: ${text}`)
            }
        }
        return { violations, images }
    }, { minTextPx: placement.minTextPx, scale, safeInsets: placement.safeInsets, maxCodeLines, isCopyFree: placement.isCopyFree === true })
    for (const image of inspection.images) {
        const factor = calculateImageUpscale({ ...image, isVector: isVectorImageSource(image.source) })
        if (factor > maxImageUpscale) inspection.violations.push(`image upscale ${factor.toFixed(2)}x exceeds ${maxImageUpscale}x: ${image.source}`)
    }
    if (templateKind === 'screenshot') inspection.violations.push(...buildScreenshotCoverageViolations(inspection.images, placement, scale))
    return inspection.violations
}

export async function renderManifest(manifestPath, { safeZones = false, sheet = false } = {}) {
    const manifestDirectory = dirname(resolve(manifestPath))
    const manifest = readManifest(manifestPath)
    const brand = validateBrand(JSON.parse(readFileSync(resolveInsideProjectRoot(manifestDirectory, manifest.brand), 'utf8')))
    const outputGroups = new Map()
    const pendingImages = []
    const violations = []
    const browser = await launchBrowser()
    try {
        for (const shot of manifest.shots) {
            const placement = getPlacement(shot.placement)
            const scale = getRenderScale(placement)
            const context = await browser.newContext({ viewport: { width: placement.width / scale, height: placement.height / scale }, deviceScaleFactor: scale })
            try {
                await context.route(/^https?:\/\//, (route) => route.abort())
                const page = await context.newPage()
                const templatePath = resolveInsideProjectRoot(manifestDirectory, shot.template)
                await page.goto(pathToFileURL(templatePath).href, { waitUntil: 'load' })
                await preparePage(page, { brand, placement, scale, manifestDirectory, shot, safeZones })
                await page.evaluate(() => document.fonts.ready)
                const codeViolations = await fitPage(page, placement, scale)
                const pageViolations = [...codeViolations, ...await collectPageViolations(page, placement, scale, readTemplateKind(readFileSync(templatePath, 'utf8'), shot.template))]
                if (pageViolations.length) {
                    violations.push(...pageViolations.map((violation) => `${shot.out}: ${violation}`))
                    continue
                }
                const bytes = await page.screenshot({ type: 'png', fullPage: false, omitBackground: false, animations: 'disabled' })
                const pngViolations = buildPngViolations(bytes, placement, shot.out)
                violations.push(...pngViolations)
                if (pngViolations.length) continue
                const outputPath = resolveInsideProjectRoot(manifestDirectory, shot.out)
                const outputDirectory = dirname(outputPath)
                pendingImages.push({ outputPath, bytes })
                if (!outputGroups.has(outputDirectory)) outputGroups.set(outputDirectory, { altText: {}, sources: {} })
                const outputGroup = outputGroups.get(outputDirectory)
                outputGroup.altText[basename(outputPath)] = shot.alt
                if (shot.source) outputGroup.sources[basename(outputPath)] = shot.source
                console.log(`${shot.out}: ${placement.width}x${placement.height}, ${bytes.length} bytes`)
            } catch (error) {
                violations.push(`${shot.out}: ${error.message}`)
            } finally {
                await context.close()
            }
        }
    } finally {
        await browser.close()
    }
    if (violations.length) throw new Error(violations.join('\n'))
    for (const { outputPath, bytes } of pendingImages) {
        mkdirSync(dirname(outputPath), { recursive: true })
        writeFileRefusingSymlink(outputPath, bytes)
    }
    const sheetTitle = sheet ? (safeZones ? 'Social images: safe-zone review' : 'Social images') : undefined
    for (const [outputDirectory, outputGroup] of outputGroups) {
        try {
            writeAltTextAndSheet(outputDirectory, outputGroup.altText, { sheetTitle, renderedSourcesByFileName: outputGroup.sources })
        } catch (error) {
            violations.push(`${outputDirectory}: ${error.message}`)
        }
    }
    if (violations.length) throw new Error(violations.join('\n'))
}

export function readManifest(manifestPath) {
    const manifestDirectory = dirname(resolve(manifestPath))
    return validateManifest(JSON.parse(readFileSync(manifestPath, 'utf8')), {
        manifestDirectory,
        templateExists: (template) => existsSync(resolveInsideProjectRoot(manifestDirectory, template)),
        readTemplateSource: (template) => readFileSync(resolveInsideProjectRoot(manifestDirectory, template), 'utf8'),
    })
}

export function parseRenderArguments(argumentList) {
    const usage = 'usage: node render.mjs --manifest <path> [--check] [--safe-zones] [--sheet]'
    let parsedArguments
    try {
        parsedArguments = parseArgs({ args: argumentList, strict: true, allowPositionals: false, options: { manifest: { type: 'string' }, check: { type: 'boolean' }, 'safe-zones': { type: 'boolean' }, sheet: { type: 'boolean' } } })
    } catch {
        throw new Error(usage)
    }
    if (!isNonemptyString(parsedArguments.values.manifest)) throw new Error(usage)
    return parsedArguments.values
}

async function main() {
    const flags = parseRenderArguments(process.argv.slice(2))
    if (flags.check) {
        console.log(checkManifest(flags.manifest).join('\n'))
        return
    }
    await renderManifest(flags.manifest, { safeZones: flags['safe-zones'] === true, sheet: flags.sheet === true })
}

if (process.argv[1] && existsSync(process.argv[1]) && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) {
    main().catch((error) => {
        console.error(error.message)
        process.exitCode = 1
    })
}
