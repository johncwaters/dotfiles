const smallestCopyScale = 0.6

const copyScaleSteps = 8

function listCopyScales() {
    const stepSize = (1 - smallestCopyScale) / copyScaleSteps
    return Array.from({ length: copyScaleSteps }, (_, index) => 1 - stepSize * (index + 1))
}

export async function fitCopy(page) {
    return page.evaluate(async (copyScales) => {
        await document.fonts.ready
        await Promise.allSettled([...document.images].map((image) => image.decode()))
        const main = document.querySelector('main')
        const isCarouselSlide = document.querySelector('[data-carousel-progress] > *') !== null
        if (!main || isCarouselSlide) return 1
        const doesSpill = (element) => {
            const style = getComputedStyle(element)
            const rectangle = element.getBoundingClientRect()
            if (!rectangle.height || style.display === 'inline' || ['absolute', 'fixed'].includes(style.position)) return false
            const container = element.parentElement.getBoundingClientRect()
            const isWiderThanItsBox = !element.matches('[data-slot-code]') && element.scrollWidth > element.clientWidth + 1
            return isWiderThanItsBox || rectangle.top < container.top - 1 || rectangle.bottom > container.bottom + 1
        }
        const hasSpill = () => [...main.querySelectorAll(':not(img, svg, svg *)')].some(doesSpill)
        if (!hasSpill()) return 1
        const canvasWidth = parseFloat(getComputedStyle(main).getPropertyValue('--canvas-width'))
        for (const copyScale of copyScales) {
            main.style.setProperty('--canvas-width', `${canvasWidth * copyScale}px`)
            if (!hasSpill()) return copyScale
        }
        main.style.removeProperty('--canvas-width')
        return 1
    }, listCopyScales())
}
