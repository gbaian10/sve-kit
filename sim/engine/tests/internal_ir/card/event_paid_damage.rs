use super::*;

pub(super) fn aura_follower(mut abilities: Vec<Located<Ability>>) -> WellFormedCardProgram {
    let mut aura = static_keywords::conditional_keyword();
    aura.node.id = AbilityId(500);
    aura.node.scope = ScopeId(500);
    let Effect::Continuous {
        condition, patch, ..
    } = &mut aura.node.declarations[0]
    else {
        panic!("static keyword")
    };
    *condition = None;
    *patch = CharacteristicPatch::GrantAbility {
        abilities: vec![GrantedAbility::Keyword {
            keyword: KeywordId::Aura,
        }],
    };
    abilities.push(aura);
    card(abilities)
}
