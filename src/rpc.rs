use crate::mymedia::organizer::v1::{
    Advice, AssessRequest, AssessResponse, CompareRequest, CompareResponse, Comparison,
    DestinationsRequest, DestinationsResponse, Group, OrganizerService, PlanRequest, PlanResponse,
    Release,
};
use crate::operation::{Request, process};
use connectrpc::{ConnectError, RequestContext, Response, ServiceRequest, ServiceResult};

use media_organizer_core::{compare, naming};
use serde_json::{Value, json};
use std::path::Path;

pub(super) struct Service;

fn destination(release: &Release) -> Result<String, ConnectError> {
    naming::destination(naming::Release {
        original: &release.original,
        parent: Some(Path::new(&release.parent)),
        title: &release.title,
        year: &release.year,
        season: &release.season,
        episode: &release.episode,
        quality: &release.quality,
        naming: &release.naming,
        tmdb_id: release.tmdb_id.as_deref(),
    })
    .map(|path| path.to_string_lossy().into_owned())
    .map_err(ConnectError::invalid_argument)
}

fn group_input(group: Group) -> Result<Value, ConnectError> {
    let mut files = Vec::with_capacity(group.files.len());
    for (id, candidate) in group.files.into_iter().enumerate() {
        let info: Value = serde_json::from_str(&candidate.info_json)
            .map_err(|_| ConnectError::invalid_argument("invalid probe record"))?;
        files.push(
            json!({"id":id, "path":candidate.name,"info":info,"bytes":candidate.bytes,
            "problem":if candidate.damaged{"damaged"}else{""}}),
        );
    }
    Ok(json!({"kind":group.kind,"files":files}))
}

fn group_output(group: &Value) -> Comparison {
    let files = group["files"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|file| Advice {
            edition: file["edition"].as_str().unwrap_or_default().into(),
            warnings: file["warnings"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            ..Default::default()
        })
        .collect();
    let recommendation = &group["recommendation"];
    Comparison {
        files,
        keep: recommendation["id"].as_u64().map(|n| n as u32),
        reason: recommendation["reason"].as_str().unwrap_or_default().into(),
        ..Default::default()
    }
}

#[allow(refining_impl_trait)]
impl OrganizerService for Service {
    async fn destinations(
        &self,
        _: RequestContext,
        request: ServiceRequest<'_, DestinationsRequest>,
    ) -> ServiceResult<DestinationsResponse> {
        let paths = request
            .to_owned_message()
            .releases
            .iter()
            .map(destination)
            .collect::<Result<_, _>>()?;
        Response::ok(DestinationsResponse {
            paths,
            ..Default::default()
        })
    }

    async fn compare(
        &self,
        _: RequestContext,
        request: ServiceRequest<'_, CompareRequest>,
    ) -> ServiceResult<CompareResponse> {
        let mut groups = request
            .to_owned_message()
            .groups
            .into_iter()
            .map(group_input)
            .collect::<Result<Vec<_>, _>>()?;
        compare(&mut groups);
        Response::ok(CompareResponse {
            groups: groups.iter().map(group_output).collect(),
            ..Default::default()
        })
    }

    async fn plan(
        &self,
        _: RequestContext,
        request: ServiceRequest<'_, PlanRequest>,
    ) -> ServiceResult<PlanResponse> {
        let input = request.to_owned_message();
        let result = process(Request::Plan {
            template: input.template,
            fields: input.fields.into_iter().collect(),
        })
        .map_err(ConnectError::invalid_argument)?;
        Response::ok(PlanResponse {
            path: result["path"].as_str().unwrap_or_default().into(),
            ..Default::default()
        })
    }
    async fn assess(
        &self,
        _: RequestContext,
        request: ServiceRequest<'_, AssessRequest>,
    ) -> ServiceResult<AssessResponse> {
        let input = request.to_owned_message();
        let files = input
            .files_json
            .iter()
            .map(|item| serde_json::from_str(item))
            .collect::<Result<_, _>>()
            .map_err(|_| ConnectError::invalid_argument("invalid file record"))?;
        let result = process(Request::Assess {
            files,
            kind: input.kind,
        })
        .map_err(ConnectError::invalid_argument)?;
        Response::ok(AssessResponse {
            group_json: result.to_string(),
            ..Default::default()
        })
    }
}
