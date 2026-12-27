//! The code that one says to the other: a number, under which the mailbox server keeps the messages, and words that never leave the
//! two computers.

use crate::keys::random;

/// The words that both sides have to have. Two of them are one of 65,536; a wrong guess uses the code up.
const WORDS: usize = 2;

/// "7-guitarist-revenge" for the number 7.
pub fn new(plate: &str) -> String {
    let odd: Vec<&str> = ODD.split(' ').collect();
    let even: Vec<&str> = EVEN.split(' ').collect();
    let words = random::<WORDS>().into_iter().enumerate().map(|(i, b)| if i % 2 == 0 { odd[b as usize] } else { even[b as usize] });
    std::iter::once(plate).chain(words).collect::<Vec<_>>().join("-")
}

/// As it was meant: codes are written down, read out and pasted with what stood around them. None: this is no code.
pub fn read(text: &str) -> Option<String> {
    let text = text.trim().to_lowercase();
    // How the other programs say it: "wormhole receive 7-guitarist-revenge".
    let text = text.rsplit("receive ").next()?;
    let parts: Vec<&str> = text.split(|c: char| c == '-' || c.is_whitespace()).filter(|p| !p.is_empty()).collect();
    let good = parts.len() >= 2 && plate(parts[0]) && text.len() <= 200 && !text.chars().any(char::is_control);
    good.then(|| parts.join("-"))
}
/// Whether the server would take it as the number of a code.
pub fn plate(text: &str) -> bool {
    (1..=40).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
}
/// The number alone.
pub fn plate_of(code: &str) -> &str {
    code.split('-').next().unwrap_or_default()
}

// The PGP word list, in the order of its bytes. The words of the two lists sound different, so one that is left out is noticed.
const EVEN: &str = "\
    aardvark absurd accrue acme adrift adult afflict ahead aimless algol allow alone ammo ancient apple artist assume athens atlas aztec baboon backfield \
    backward banjo beaming bedlamp beehive beeswax befriend belfast berserk billiard bison blackjack blockade blowtorch bluebird bombast bookshelf \
    brackish breadline breakup brickyard briefcase burbank button buzzard cement chairlift chatter checkup chisel choking chopper christmas clamshell \
    classic classroom cleanup clockwork cobra commence concert cowbell crackdown cranky crowfoot crucial crumpled crusade cubic dashboard deadbolt \
    deckhand dogsled dragnet drainage dreadful drifter dropper drumbeat drunken dupont dwelling eating edict egghead eightball endorse endow enlist erase \
    escape exceed eyeglass eyetooth facial fallout flagpole flatfoot flytrap fracture framework freedom frighten gazelle geiger glitter glucose goggles \
    goldfish gremlin guidance hamlet highchair hockey indoors indulge inverse involve island jawbone keyboard kickoff kiwi klaxon locale lockup merit \
    minnow miser mohawk mural music necklace neptune newborn nightbird oakland obtuse offload optic orca payday peachy pheasant physique playhouse pluto \
    preclude prefer preshrunk printer prowler pupil puppy python quadrant quiver quota ragtime ratchet rebirth reform regain reindeer rematch repay \
    retouch revenge reward rhythm ribcage ringbolt robust rocker ruffled sailboat sawdust scallion scenic scorecard scotland seabird select sentence \
    shadow shamrock showgirl skullcap skydive slingshot slowdown snapline snapshot snowcap snowslide solo southward soybean spaniel spearhead spellbind \
    spheroid spigot spindle spyglass stagehand stagnate stairway standard stapler steamship sterling stockman stopwatch stormy sugar surmount suspense \
    sweatband swelter tactics talon tapeworm tempest tiger tissue tonic topmost tracker transit trauma treadmill trojan trouble tumor tunnel tycoon uncut \
    unearth unwind uproot upset upshot vapor village virus vulcan waffle wallet watchword wayside willow woodlark zulu";
const ODD: &str = "\
    adroitness adviser aftermath aggregate alkali almighty amulet amusement antenna applicant apollo armistice article asteroid atlantic atmosphere \
    autopsy babylon backwater barbecue belowground bifocals bodyguard bookseller borderline bottomless bradbury bravado brazilian breakaway burlington \
    businessman butterfat camelot candidate cannonball capricorn caravan caretaker celebrate cellulose certify chambermaid cherokee chicago clergyman \
    coherence combustion commando company component concurrent confidence conformist congregate consensus consulting corporate corrosion councilman \
    crossover crucifix cumbersome customer dakota decadence december decimal designing detector detergent determine dictator dinosaur direction disable \
    disbelief disruptive distortion document embezzle enchanting enrollment enterprise equation equipment escapade eskimo everyday examine existence \
    exodus fascinate filament finicky forever fortitude frequency gadgetry galveston getaway glossary gossamer graduate gravity guitarist hamburger \
    hamilton handiwork hazardous headwaters hemisphere hesitate hideaway holiness hurricane hydraulic impartial impetus inception indigo inertia infancy \
    inferno informant insincere insurgent integrate intention inventive istanbul jamaica jupiter leprosy letterhead liberty maritime matchmaker maverick \
    medusa megaton microscope microwave midsummer millionaire miracle misnomer molasses molecule montana monument mosquito narrative nebula newsletter \
    norwegian october ohio onlooker opulent orlando outfielder pacific pandemic pandora paperweight paragon paragraph paramount passenger pedigree pegasus \
    penetrate perceptive performance pharmacy phonetic photograph pioneer pocketful politeness positive potato processor provincial proximate puberty \
    publisher pyramid quantity racketeer rebellion recipe recover repellent replica reproduce resistor responsive retraction retrieval retrospect revenue \
    revival revolver sandalwood sardonic saturday savagery scavenger sensation sociable souvenir specialist speculate stethoscope stupendous supportive \
    surrender suspicious sympathy tambourine telephone therapist tobacco tolerance tomorrow torpedo tradition travesty trombonist truncated typewriter \
    ultimate undaunted underfoot unicorn unify universe unravel upcoming vacancy vagabond vertigo virginia visitor vocalist voyager warranty waterloo \
    whimsical wichita wilmington wyoming yesteryear yucatan";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_read_as_it_was_meant() {
        for text in ["7-guitarist-revenge", " 7 Guitarist  revenge\r\n", "wormhole receive 7-guitarist-revenge", "7-guitarist-revenge-"] {
            assert_eq!(read(text).as_deref(), Some("7-guitarist-revenge"), "{text:?}");
        }
        for text in ["", "7", "guitarist-revenge", "7-", "x7-guitarist", "-guitarist-revenge", &format!("{}-a", "1".repeat(41)), &format!("1-{}", "a".repeat(300))] {
            assert_eq!(read(text), None, "{text:?}");
        }
        assert_eq!(plate_of("12-a-b"), "12");
    }
    #[test]
    fn new_codes_can_be_read_and_differ() {
        assert!([ODD, EVEN].iter().all(|l| l.split(' ').count() == 256));
        let all: std::collections::HashSet<String> = (0..50).map(|_| new("12")).collect();
        assert!(all.len() > 40);
        assert!(all.iter().all(|c| read(c).as_ref() == Some(c) && c.split('-').count() == 1 + WORDS));
    }
}
