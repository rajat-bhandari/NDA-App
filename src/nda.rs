//! The wording of the agreement. Edit this file to change the NDA.
//!
//! `**double asterisks**` print in bold. Both PDFs (blank and final) use this
//! same text, so what the parties read in one is what they get in the other.

pub const TITLE: &str = "Non-Disclosure Agreement";

pub const OPENING: &str = "This Non-Disclosure Agreement (the **“Agreement”**) takes effect on the date given below (the **“Effective Date”**) and is made between the First Party and the Second Party named below (each a **“Party”** and together the **“Parties”**).";

pub struct Clause {
    pub heading: &'static str,
    pub text: &'static str,
    /// Lettered points: (a), (b) and so on.
    pub points: &'static [&'static str],
    /// Text that follows the lettered points.
    pub tail: &'static str,
}

pub const CLAUSES: &[Clause] = &[
    Clause {
        heading: "Purpose",
        text: "The Parties wish to share information with each other to discuss and carry out work between them, including identifying, securing and protecting intellectual property rights (the **“Purpose”**). Either Party may give or receive information, and this Agreement binds both Parties equally.",
        points: &[],
        tail: "",
    },
    Clause {
        heading: "Confidential Information",
        text: "**“Confidential Information”** means all non-public information that one Party makes available to the other for the Purpose, in any form and whether or not it is marked confidential. It includes inventions, designs, unpublished applications for intellectual property rights, trade secrets, know-how, technical data, software, business, financial and customer information, and information about third parties.",
        points: &[],
        tail: "",
    },
    Clause {
        heading: "Duties",
        text: "Each Party shall:",
        points: &[
            "keep the other Party’s Confidential Information secret and protect it with at least reasonable care;",
            "use and copy it only as needed for the Purpose;",
            "share it only with those employees, advisers and authorised representatives who need it for the Purpose and are bound by confidentiality duties at least as strict as these, and answer for any breach by them;",
            "follow the export and data protection rules that apply to it when it sends that information across borders; and",
            "tell the other Party without delay if it learns of any loss, misuse or unauthorised disclosure.",
        ],
        tail: "",
    },
    Clause {
        heading: "Exceptions",
        text: "Clause 3 does not apply to information that a Party can show:",
        points: &[
            "is or becomes public without a breach of this Agreement;",
            "it already held, or later obtained from another source, lawfully and free of any duty of confidence;",
            "it developed independently, without using the other Party’s Confidential Information; or",
            "the other Party has agreed in writing may be released.",
        ],
        tail: "If only part of the information falls within an exception, the rest stays protected. If a law, court or public authority requires a Party to disclose Confidential Information, that Party may disclose only what is required and shall tell the other Party beforehand where it lawfully can.",
    },
    Clause {
        heading: "Ownership",
        text: "Confidential Information remains the property of the Party that provided it and is given “as is”, without any warranty. This Agreement grants no licence or other right in it or in any intellectual property. Without the other Party’s prior written approval, neither Party shall make or sell anything based on the other Party’s Confidential Information, or file or register any right based on it. Acting within the terms of such an approval is not a breach of this Agreement.",
        points: &[],
        tail: "",
    },
    Clause {
        heading: "Term and return",
        text: "This Agreement lasts for three years from the Effective Date. Either Party may end it earlier by giving thirty days’ written notice. Clauses 3, 4 and 5 continue after it ends for as long as the information remains confidential. When this Agreement ends, or earlier on written request, each Party shall promptly return or destroy the other Party’s Confidential Information and all copies, except any copy that the law requires it to keep, which stays protected by this Agreement.",
        points: &[],
        tail: "",
    },
    Clause {
        heading: "General",
        text: "This Agreement is the whole agreement between the Parties on its subject and replaces any earlier understanding. It may be changed only in writing signed by both Parties, and a right under it may be waived only in writing by the Party that holds it. Neither Party may transfer this Agreement without the other’s written consent, and it binds each Party’s heirs and successors. Notices shall be in writing and sent to the address or email address given above, or to a replacement notified in writing. If any part of this Agreement cannot be enforced, the rest remains in force. It may be signed in separate copies, which together form one agreement.",
        points: &[],
        tail: "",
    },
    Clause {
        heading: "Disputes",
        text: "The Parties shall first try in good faith to settle any dispute about this Agreement by discussion. If it is not settled within thirty days of one Party’s written notice of the dispute, either Party may use any remedy lawfully available to it. A Party may seek urgent relief at any time to prevent or stop a breach.",
        points: &[],
        tail: "",
    },
];

pub const CLOSING: &str = "The Parties have read, understood and accepted this Agreement, which takes effect on the Effective Date.";

#[cfg(test)]
mod tests {
    use super::*;

    fn all_text() -> String {
        let mut s = format!("{TITLE} {OPENING} {CLOSING}");
        for c in CLAUSES {
            s += &format!(" {} {} {} {}", c.heading, c.text, c.points.join(" "), c.tail);
        }
        s
    }

    #[test]
    fn wording_names_no_law_region_or_country_and_no_one_sided_roles() {
        let t = all_text().to_lowercase();
        for w in [
            "india", "mumbai", "governing law", "governed by", "jurisdiction", "arbitrat",
            "receiving party", "disclosing party", "providing party", "recipient", "interested party",
        ] {
            assert!(!t.contains(w), "found {w:?}");
        }
        assert!(!t.contains('\u{2014}') && !t.contains('\u{2013}'), "no dashes");
        assert_eq!(all_text().matches("**").count() % 2, 0);
    }

    #[test]
    fn cross_references_point_at_the_right_clauses() {
        let n = |h: &str| CLAUSES.iter().position(|c| c.heading == h).unwrap() + 1;
        assert_eq!((n("Duties"), n("Exceptions"), n("Ownership")), (3, 4, 5));
        assert!(CLAUSES[n("Exceptions") - 1].text.starts_with("Clause 3 "));
        assert!(CLAUSES[n("Term and return") - 1].text.contains("Clauses 3, 4 and 5"));
    }
}
