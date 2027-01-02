import CLoomBridge
import Foundation

extension LoomTextEditor {
    public func checkTextNow() {
        if let id = lines.editor?.id { _ = loom_checking_record(id, true, false, .init(), 0, length) }
        checkText(in: NSRange(location: 0, length: length), skippingCaretWord: false)
        refresh()
    }

    public func spellingMark(at index: Int) -> SpellingMark? {
        guard lines.hasFlags, index >= 0, index < length else { return nil }
        return SpellingMark(rawValue: loom_checking_mark(lines.session, index).state)
    }

    func textCheckingSettingsChanged() {
        onTextCheckingSettingsChange?()
        checkTextNow()
    }

    func checkPendingText() {
        guard let id = lines.editor?.id else { return }
        let range = loom_checking_rechecks(id, true, composition != nil, .init())
        if range.location != NSNotFound { checkText(in: NSRange(range), skippingCaretWord: positions.run.typing) }
    }

    func recheckSkippedWord() -> Bool {
        guard let id = lines.editor?.id else { return false }
        let skipped = loom_checking_rechecks(id, false, false, selection.checking)
        guard skipped.location != NSNotFound else { return false }
        checkText(in: NSRange(skipped), skippingCaretWord: false)
        return true
    }

    func classify(_ results: [LoomTextCheckingSession.CheckResult], spells: Bool, scope: NSRange, caret: Int? = nil, after selection: NSRange? = nil) -> LoomCheckingFlags {
        var rows = results.flatMap { result -> [Int] in
            switch result {
            case let .spelling(range): return [LoomTextCheckingSession.Mark.spelling.rawValue, 0, range.location, range.length]
            case let .grammar(outer, details): return details.flatMap { [LoomTextCheckingSession.Mark.grammar.rawValue, outer.location, $0.location, $0.length] }
            }
        }
        let ask = { [self] in loom_checking_classify(lines.session, scope.checking, $0, &rows, rows.count / 4, caret != nil, caret ?? 0, length, selection?.checking ?? .init(location: -1, length: 0)) }
        let found = spells ? askSpeller(isPending: \.pending, ask) : ask(0)
        waitForSpeller(found.pending)
        return found
    }

    func checkText(in proposed: NSRange, skippingCaretWord: Bool) {
        let enabled = isContinuousSpellCheckingEnabled || isGrammarCheckingEnabled
        guard enabled || lines.hasFlags else { return }
        let paragraphs = characters.paragraphRange(for: clamp(proposed))
        guard paragraphs.length > 0 else { return }
        let caret = skippingCaretWord && selection.length == 0 ? selection.location : nil
        let results = enabled ? checkingResults(in: paragraphs, spelling: isContinuousSpellCheckingEnabled, grammar: isGrammarCheckingEnabled, typingAt: caret) : []
        lines.hasFlags = classify(results, spells: isContinuousSpellCheckingEnabled, scope: paragraphs, caret: caret).marked
    }

    static func planSubstitutions(_ candidates: [LoomTextCheckingSession.SubstitutionCandidate], caret: Int, typedLength: Int) -> [LoomTextCheckingSession.SubstitutionCandidate] {
        let before = caret - typedLength
        return candidates.reduce(into: []) { kept, c in
            let r = c.range, end = NSMaxRange(r)
            let fits = c.kind == .quote ? r.location <= caret - 1 && end >= caret : c.kind == .dash ? end >= before : end == before
            if fits, !kept.contains(where: { max($0.range.location, r.location) < min(NSMaxRange($0.range), end) }) { kept.append(c) }
        }.sorted { $0.range.location > $1.range.location }
    }

    static func typingKinds(_ typed: String, _ last: Unicode.Scalar, _ quotes: Bool, _ dashes: Bool, _ corrections: Bool, _ replacements: Bool) -> LoomTextCheckingSession.SubstitutionKinds {
        let quote = typed == "\"" || typed == "'", boundary = !quote && CharacterSet.whitespacesAndNewlines.union(.punctuationCharacters).contains(last)
        return [quotes && quote ? .quote : [], dashes ? .dash : [], corrections && boundary ? .correction : [], replacements && boundary ? .replacement : []]
    }

    func substituteAfterTyping(_ typed: String) {
        guard composition == nil, selection.length == 0 else { return }
        defer { correctTypedWord(after: typed) }
        guard let last = typed.unicodeScalars.last else { return }
        let kinds = Self.typingKinds(typed, last, isAutomaticQuoteSubstitutionEnabled, isAutomaticDashSubstitutionEnabled, isAutomaticSpellingCorrectionEnabled, isAutomaticTextReplacementEnabled)
        let caret = min(selection.location, length)
        guard !kinds.isEmpty, caret > 0 else { return }
        let start = characters.paragraphRange(for: NSRange(location: caret - 1, length: 0)).location
        guard caret > start else { return }
        let planned = Self.planSubstitutions(substitutions(kinds, in: NSRange(location: start, length: caret - start)), caret: caret, typedLength: (typed as NSString).length)
        guard !planned.isEmpty else { return }
        let applied = planned.compactMap { replace($0.range, keepingStyleIn: $0.replacement) ? [$0.range.location, $0.range.length, ($0.replacement as NSString).length] : nil }
        let next = loom_typing_caret(caret, applied.flatMap { $0 }, applied.count, length, 0, 0)
        setSelection(NSRange(location: next, length: 0), user: false)
    }

    func misspelledRange(at index: Int) -> NSRange? {
        guard lines.hasFlags else { return nil }
        let found = loom_checking_mark(lines.session, index).spelling
        return found.length > 0 ? NSRange(location: found.location, length: found.length) : nil
    }

    static func checkingSetting(_ setting: LoomEditorChecking) -> ReferenceWritableKeyPath<LoomTextEditor, Bool>? {
        switch setting {
        case .spelling: return \.isContinuousSpellCheckingEnabled
        case .grammar: return \.isGrammarCheckingEnabled
        case .correction: return \.isAutomaticSpellingCorrectionEnabled
        case .quotes: return \.isAutomaticQuoteSubstitutionEnabled
        case .dashes: return \.isAutomaticDashSubstitutionEnabled
        case .replacement: return \.isAutomaticTextReplacementEnabled
        case .smart: return \.smartInsertDeleteEnabled
        case .links: return \.isAutomaticLinkDetectionEnabled
        case .detectors: return \.isAutomaticDataDetectionEnabled
        default: return nil
        }
    }

    func apply(_ guess: TextEditorSpellingChoice) {
        guard let replacement = guess.replacement, guess.applies(to: characters) else { return }
        _ = replace(guess.range, keepingStyleIn: replacement)
    }

    func selectNextMisspelling() -> Bool {
        guard length > 0 else { return false }
        let whole = NSRange(location: 0, length: length)
        let results = checkingResults(in: whole, spelling: true, grammar: false, typingAt: nil)
        let next = classify(results, spells: true, scope: whole, after: selection).next
        guard next.length > 0 else {
            showMisspelling("")
            return false
        }
        let range = NSRange(next)
        select(range)
        showMisspelling(characters.substring(with: range))
        return true
    }

    func menu(at point: CGPoint?, guesses: (NSRange) -> [String]) -> (misspelling: LoomMisspelling?, lookUp: TextEditorSpellingChoice?) {
        guard !isSecret else { return (nil, nil) }
        let text = characters
        let misspelling = point.flatMap { misspelledRange(at: index(at: $0)) }.map {
            LoomMisspelling(range: $0, word: text.substring(with: $0), guesses: guesses($0))
        }
        let lookup = lookUpRange(at: point).map {
            TextEditorSpellingChoice(range: $0, word: text.substring(with: $0), replacement: nil)
        }
        return (misspelling, lookup)
    }

    private func lookUpRange(at point: CGPoint?) -> NSRange? {
        if selection.length > 0 { return selection }
        guard let point, length > 0 else { return nil }
        let word = wordRange(at: hit(point).character)
        guard word.length > 0 else { return nil }
        return characters.substring(with: word).unicodeScalars.contains { $0.properties.isAlphabetic || $0.properties.numericType != nil } ? word : nil
    }

    func changeCase(_ change: LoomEditorCommand) -> Bool {
        guard isEditable else { return false }
        unmark()
        let range = selection.length > 0 ? selection : wordRange(at: head)
        guard range.length > 0 else { return false }
        let original = lines.text.attributedSubstring(from: range)
        func transform(_ text: String) -> String {
            switch change {
            case .upper: return text.uppercased()
            case .lower: return text.lowercased()
            default: return text.capitalized
            }
        }
        let result = NSMutableAttributedString(string: transform(original.string))
        var start = 0
        original.enumerateAttributes(in: NSRange(location: 0, length: original.length), options: []) { attributes, run, _ in
            let end = transform((original.string as NSString).substring(to: NSMaxRange(run))).utf16.count
            result.setAttributes(attributes, range: NSRange(location: start, length: max(start, end) - start))
            start = end
        }
        guard result.string != original.string else { return true }
        guard edit(.other, replacing: range, with: result, checks: true) else { return false }
        setSelection(NSRange(location: range.location, length: result.length), user: false)
        return true
    }

    func replaceInSelection(_ kind: LoomTextCheckingSession.SubstitutionKinds) -> Bool {
        guard isEditable, length > 0 else { return false }
        unmark()
        let initial = selection, range = initial.length > 0 ? initial : NSRange(location: 0, length: length)
        let ordered = substitutions(kind, in: range).filter { $0.range.length == 0 || ($0.range.location >= range.location && NSMaxRange($0.range) <= NSMaxRange(range)) }.sorted { $0.range.location > $1.range.location }
        guard !ordered.isEmpty else { return true }
        var end = NSMaxRange(range), caret = initial.location, any = false
        if editAsOneStep({
            for match in ordered where replace(match.range, keepingStyleIn: match.replacement) {
                let rep = (match.replacement as NSString).length
                end += rep - match.range.length
                caret = NSMaxRange(match.range) <= caret ? caret + rep - match.range.length : match.range.location < caret ? match.range.location + rep : caret
                any = true
            }
            return any
        }) {
            setSelection(initial.length == 0 ? NSRange(location: caret, length: 0) : NSRange(location: range.location, length: max(0, end - range.location)), user: false)
            if initial.length == 0 { updateTypingAttributes() }
        }
        return true
    }
}
